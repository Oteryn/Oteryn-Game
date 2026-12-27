use super::*;

/// A screen and a little more: whoever a player names stands here almost always.
const NAMED_NEAR_REACH: u16 = 16;

fn slot_index(actor: ExactActorRef) -> Option<usize> {
    usize::try_from(actor.actor_local_id()).ok()?.checked_sub(1)
}

impl Slot {
    /// The generation of the player, creature or NPC in this slot.
    const fn placed_generation(&self) -> Option<u64> {
        match self {
            Self::Occupied { generation, .. }
            | Self::CreatureOccupied { generation, .. }
            | Self::NpcOccupied { generation, .. } => Some(*generation),
            Self::VacantReusable { .. }
            | Self::CreatureReserved { .. }
            | Self::Exhausted { .. } => None,
        }
    }
}

impl CurrentOwnerExactActorCommit<'_> {
    /// Test builds only: read the borrowed carrier. No mutable carrier crosses this boundary.
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_carrier(&self) -> &ChannelActorCarrier {
        self.carrier
    }

    pub fn commit_damage(
        &mut self,
        actor: ExactActorRef,
        command: OwnerDamageCommand<'_>,
    ) -> Result<OwnerDamageResult, CarrierError> {
        self.carrier.commit_creature_damage_with_pin_inner(
            self.continuity,
            actor.0,
            command,
            None,
            false,
            self.content,
            Some(ABILITY01_EFFECT_PLAN_ENTRIES_MAX),
            self.now_ms,
            self.now_us,
        )
    }

    /// D132/D3-3 + D141: the same owner-authoritative damage commit, additionally attributing the
    /// applied HP loss to `attacker`'s running per-creature damage total
    /// (`COMBAT01-DAMAGE-CONTRIBUTORS-PER-CREATURE`, capped at
    /// [`COMBAT01_DAMAGE_CONTRIBUTORS_PER_CREATURE_MAX`]). The replay identity of an attributed
    /// commit is derived by the carrier from `attacker` alone: `command.occurrence` is not read,
    /// so a caller can never present one command's identity under another's bytes. An idempotent
    /// replay never double-attributes: it never reaches the mutation boundary a second time.
    /// Test only: the attacker is supplied, not read from a bound slot. Production writes go
    /// through [`Self::commit_damage_for_bound_attacker`] (A2, D295 item 4).
    #[cfg(any(test, feature = "test-support"))]
    pub fn commit_damage_for_attacker(
        &mut self,
        actor: ExactActorRef,
        attacker: AttackerCommand,
        command: OwnerDamageCommand<'_>,
    ) -> Result<OwnerDamageResult, CarrierError> {
        self.carrier.commit_creature_damage_with_pin_inner(
            self.continuity,
            actor.0,
            command,
            Some(attacker),
            false,
            self.content,
            Some(ABILITY01_EFFECT_PLAN_ENTRIES_MAX),
            self.now_ms,
            self.now_us,
        )
    }
}

impl CurrentOwnerExactActorCommit<'_> {
    /// A2 (D295 item 4): the current lease of the attacker's bound player slot. The slot must hold
    /// the command's session, carry no write fence and have a bound lease, checked in that order
    /// (CHARM-DESC-FENCE-LEASE §3 item 2); anything else is `SupersededAttackerSession`.
    pub fn bound_attacker_lease(
        &self,
        attacker: ExactActorRef,
        command: CommandRef,
    ) -> Result<CharacterLease, CarrierError> {
        self.carrier
            .bound_attacker_lease(self.continuity, attacker.0, command.game_session_id())
    }

    /// The attributed damage commit whose attacker authority is the bound slot of `attacker`,
    /// read in the same runtime-lock critical section as the write.
    pub fn commit_damage_for_bound_attacker(
        &mut self,
        actor: ExactActorRef,
        attacker: ExactActorRef,
        command: CommandRef,
        sub_ordinal: u16,
        damage: OwnerDamageCommand<'_>,
    ) -> Result<OwnerDamageResult, CarrierError> {
        let lease = self.bound_attacker_lease(attacker, command)?;
        let source = self
            .content
            .map(|pin| {
                self.carrier.soul_war_health_context(
                    self.continuity,
                    Some(attacker),
                    Some(command),
                    self.now_ms,
                    super::soul_war_player_source::SoulWarPlayerSourceOrigin::Combat,
                    pin,
                )
            })
            .transpose()?;
        let attribution = AttackerCommand::new(
            lease.character_id(),
            lease.generation(),
            command,
            sub_ordinal,
        );
        if let Some(result) = self.try_source_mirror_damage(
            actor,
            attacker,
            attribution,
            Some(ABILITY01_EFFECT_PLAN_ENTRIES_MAX),
            false,
            &damage,
            source.as_ref(),
        )? {
            return Ok(result);
        }
        let blood =
            self.prepare_cloak_blood_direct(actor, command, sub_ordinal, &damage, source.as_ref())?;
        let result = self.carrier.commit_creature_damage_with_pin_source_inner(
            self.continuity,
            actor.0,
            damage,
            Some(attribution),
            false,
            self.content,
            Some(ABILITY01_EFFECT_PLAN_ENTRIES_MAX),
            self.now_ms,
            source.as_ref(),
            self.now_us,
        )?;
        if result.applied {
            self.carrier.install_cloak_blood_events(blood);
        }
        if result.applied && result.health_after < result.health_before {
            self.carrier
                .record_drome_last_hitter(self.continuity, attacker, actor);
        }
        Ok(result)
    }

    /// ATTACK-1b swing identity: every swing of one attack lineage reuses the lineage's
    /// `CommandRef` (the `AttackTarget` command), and `swing_ordinal` is the swing's index within
    /// that lineage. The bound-attacker session fence is unchanged. Within one lineage the
    /// ordinal is strictly increasing (a replay returns the retained receipt; a lower or equal
    /// unretained ordinal is `StaleAttackerSequence`); against other commands of the same session
    /// the admission is deferred like a SPELL-BATCH completion, so the high-water mark never
    /// lowers.
    pub fn commit_swing_damage_for_bound_attacker(
        &mut self,
        actor: ExactActorRef,
        attacker: ExactActorRef,
        lineage: CommandRef,
        swing_ordinal: u16,
        damage: OwnerDamageCommand<'_>,
    ) -> Result<OwnerDamageResult, CarrierError> {
        let lease = self.bound_attacker_lease(attacker, lineage)?;
        let command = AttackerCommand::new(
            lease.character_id(),
            lease.generation(),
            lineage,
            swing_ordinal,
        );
        self.carrier
            .swing_lineage_admission(self.continuity, actor.0, command)?;
        // Every u16 swing ordinal is admissible: the lineage's last ordinal (`u16::MAX`) still
        // swings, and attack.rs ends the lineage after it.
        let source = self
            .content
            .map(|pin| {
                self.carrier.soul_war_health_context(
                    self.continuity,
                    Some(attacker),
                    Some(lineage),
                    self.now_ms,
                    super::soul_war_player_source::SoulWarPlayerSourceOrigin::Combat,
                    pin,
                )
            })
            .transpose()?;
        if let Some(result) = self.try_source_mirror_damage(
            actor,
            attacker,
            command,
            None,
            true,
            &damage,
            source.as_ref(),
        )? {
            return Ok(result);
        }
        let blood = self.prepare_cloak_blood_direct(
            actor,
            lineage,
            swing_ordinal,
            &damage,
            source.as_ref(),
        )?;
        let result = self.carrier.commit_creature_damage_inner_limited_source(
            self.continuity,
            actor.0,
            damage,
            Some(command),
            false,
            None,
            true,
            self.now_ms,
            source.as_ref(),
            self.now_us,
        )?;
        if result.applied {
            self.carrier.install_cloak_blood_events(blood);
        }
        if result.applied && result.health_after < result.health_before {
            self.carrier
                .record_drome_last_hitter(self.continuity, attacker, actor);
        }
        Ok(result)
    }
}

impl CurrentOwnerExactActorCommit<'_> {
    #[allow(
        clippy::too_many_arguments,
        reason = "source callback enriches the actual owner using its exact current attacker/command, policy and content inputs"
    )]
    fn try_source_mirror_damage(
        &mut self,
        actor: ExactActorRef,
        attacker: ExactActorRef,
        attribution: AttackerCommand,
        max_sub_ordinal: Option<u16>,
        deferred: bool,
        damage: &OwnerDamageCommand<'_>,
        source: Option<&super::soul_war_health::HealthSourceContext>,
    ) -> Result<Option<OwnerDamageResult>, CarrierError> {
        let index = self.carrier.validate_ref(self.continuity, actor.0)?;
        if !matches!(&self.carrier.slots[index], Slot::CreatureOccupied { spell_combat, .. }
            if spell_combat.soul_war_health.as_deref().is_some_and(|p| p.kind() == oteryn_gameplay_content::content::native_soul_war_callbacks::SoulWarHealthCallbackKind::MirrorImage))
        {
            return Ok(None);
        }
        let pin = self.content.ok_or(CarrierError::ContentPinWorldMismatch)?;
        if damage.damage <= 0 {
            return Err(CarrierError::InvalidDamage);
        }
        if damage.binding.is_empty() || attribution.lease_generation == 0 {
            return Err(CarrierError::InvalidCommitBinding);
        }
        if damage.binding.len() > MAX_OWNER_COMMIT_BINDING_BYTES {
            return Err(CarrierError::CommitBindingTooLarge);
        }
        if max_sub_ordinal.is_some_and(|max| attribution.sub_ordinal >= max) {
            return Err(CarrierError::SubOrdinalOutOfRange);
        }
        let Slot::CreatureOccupied {
            generation,
            target_identity,
            damage_contributors,
            ..
        } = &self.carrier.slots[index]
        else {
            return Err(CarrierError::NotCreature);
        };
        if *generation != actor.0.actor_local_generation.0 {
            return Err(CarrierError::StaleActorGeneration);
        }
        if target_identity.as_ref() != damage.target {
            return Err(CarrierError::CreatureTargetMismatch);
        }
        if !deferred {
            damage_contributors.admission(attribution)?;
        }
        let prefix = |digest: [u8; 32]| {
            u64::from_be_bytes([
                digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6],
                digest[7],
            ])
        };
        let context = PreProductionPositionContext {
            scope: positions::PositionScope::from_validated_scope(self.carrier.runtime_scope),
            scope_generation: self.carrier.scope_generation,
            coordinate_frame_marker: prefix(pin.frame_binding_digest()),
            map_revision_marker: prefix(pin.map_revision_digest()),
            content_generation_marker: pin.activation_sequence(),
        };
        let Some(reaction) = self.carrier.prepare_source_mirror_reaction(
            self.continuity,
            context,
            actor,
            attacker,
            attribution.session,
            source,
            damage.binding,
        )?
        else {
            return Ok(None);
        };
        self.carrier
            .apply_source_mirror_reaction(self.continuity, reaction)
            .map(Some)
    }
}

impl CurrentOwnerCombatDeath<'_> {
    pub fn committed_lethal_receipt(
        &self,
        actor: ExactActorRef,
    ) -> Result<CommittedLethalReceipt, CarrierError> {
        self.carrier
            .committed_lethal_receipt_inner(self.continuity, actor.0)
    }

    pub fn project_committed_lethal(
        &mut self,
        receipt: CommittedLethalReceipt,
    ) -> Result<&RuntimeCorpseProjection, CarrierError> {
        self.carrier
            .project_committed_lethal_inner(self.continuity, receipt, false, false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn project_committed_lethal_with_failures(
        &mut self,
        receipt: CommittedLethalReceipt,
        fail_before_write: bool,
        fail_after_write: bool,
    ) -> Result<&RuntimeCorpseProjection, CarrierError> {
        self.carrier.project_committed_lethal_inner(
            self.continuity,
            receipt,
            fail_before_write,
            fail_after_write,
        )
    }

    /// D2b: the death key and corpse position of this generation's projected
    /// committed death of `actor`, read from the owner's own projection.
    pub fn projected_death(
        &self,
        actor: ExactActorRef,
    ) -> Result<(CreatureDeathOccurrenceKey, MovementLocalPosition), CarrierError> {
        self.carrier.validate_ref(self.continuity, actor.0)?;
        if self.carrier.is_native_summon(actor) {
            return Err(CarrierError::SummonHasNoRewards);
        }
        self.carrier
            .corpse_projections
            .get(actor)
            .ok_or(CarrierError::CommittedLethalUnavailable)
            .and_then(|projection| Ok((projection.occurrence.death_key()?, projection.position())))
    }

    /// P2 4180039074: the owner clock of the turn that committed `actor`'s lethal receipt, read
    /// from the retained projection, so a replayed projection keeps its original death time.
    /// `Ok(None)` when that turn supplied no clock.
    pub fn projected_death_at_ms(&self, actor: ExactActorRef) -> Result<Option<u64>, CarrierError> {
        self.carrier.validate_ref(self.continuity, actor.0)?;
        self.carrier
            .corpse_projections
            .get(actor)
            .map(|projection| projection.death_at_ms)
            .ok_or(CarrierError::CommittedLethalUnavailable)
    }

    /// §1.3: the top-damage reward principal of `actor`'s still-live slot, under the D132
    /// tie-break of [`Self::top_damage_character`], with the winner's session identity, slot and
    /// last damage time. See [`ChannelActorCarrier::top_damage_contributor_inner`].
    pub fn top_damage_contributor(
        &self,
        actor: ExactActorRef,
    ) -> Result<TopDamagePrincipal, CarrierError> {
        self.carrier
            .top_damage_contributor_inner(self.continuity, actor.0)
    }

    /// D2b: the memoized XP `ExperienceRewardOccurrence` bytes of this
    /// generation's committed death for `character`, minting them on first
    /// call. See [`ChannelActorCarrier::reward_occurrence_inner`].
    pub fn reward_occurrence(
        &mut self,
        actor: ExactActorRef,
        character: [u8; 16],
    ) -> Result<([u8; 16], bool), CarrierError> {
        self.carrier
            .reward_occurrence_inner(self.continuity, actor.0, character)
    }

    /// D132/D3-3: the deterministic top-damage `CharacterId` for `actor`'s still-live slot in
    /// this generation, read from the owner's own bounded, in-memory `DamageContributors`
    /// accumulation. `Ok(None)` when the creature died (or is still alive) with no tracked
    /// contributor ever recorded against it (a damage-free death, or every hit came from an
    /// untracked 17th-plus attacker). This reads only live slot state, never
    /// `corpse_projections`: like the rest of D132's accumulation, the answer does not outlive
    /// this generation (D52). D3-2 is the composition point that reads this at the same moment
    /// it extracts `(death, corpse)`, before the corpse's own MINT.
    #[allow(
        dead_code,
        reason = "no production caller yet; D3-2 wires this into settle_creature_death_rewards"
    )]
    pub fn top_damage_character(
        &self,
        actor: ExactActorRef,
    ) -> Result<Option<CharacterId>, CarrierError> {
        self.carrier
            .top_damage_character_inner(self.continuity, actor.0)
    }
}

impl CurrentOwnerExactActorLookup<'_> {
    /// One direct slot/generation lookup. Invalid, vacant and misrouted refs
    /// share one failure; no actor payload or carrier authority is returned.
    pub fn contains(&self, actor: ExactActorRef) -> bool {
        let Ok(index) = self.carrier.validate_ref(self.continuity, actor.0) else {
            return false;
        };
        match &self.carrier.slots[index] {
            Slot::Occupied {
                generation,
                committed,
                ..
            } => *committed && *generation == actor.0.actor_local_generation.0,
            Slot::CreatureOccupied {
                generation, health, ..
            } => *generation == actor.0.actor_local_generation.0 && *health > 0,
            Slot::VacantReusable { .. }
            | Slot::Exhausted { .. }
            | Slot::CreatureReserved { .. }
            | Slot::NpcOccupied { .. } => false,
        }
    }
}

impl ChannelRuntimeV1 {
    /// [`CurrentOwnerCombatDeath::top_damage_contributor`] for a caller that only looks.
    pub fn top_damage_contributor(
        &self,
        actor: ExactActorRef,
    ) -> Result<TopDamagePrincipal, CarrierError> {
        self.carrier
            .top_damage_contributor_inner(&self.continuity, actor.0)
    }

    /// The live creatures of [`Self::visible_entities`] whose definition identity
    /// `selects`, in the same order.
    pub fn visible_creatures_identified_by(
        &self,
        selects: impl Fn(&[u8]) -> bool,
    ) -> Vec<(ExactActorRef, MovementLocalPosition)> {
        let context = self.pinned_position_context();
        let carrier = &self.carrier;
        carrier
            .occupied
            .iter()
            .filter_map(|index| carrier.slots.get(usize::try_from(*index).ok()?))
            .filter_map(|slot| match slot {
                Slot::CreatureOccupied {
                    health,
                    target_identity,
                    position: Some(version),
                    ..
                } if *health > 0
                    && version.context == context
                    && selects(target_identity.as_ref()) =>
                {
                    Some((
                        ExactActorRef(ActorRef::from_scoped_owner_parts(
                            carrier.runtime_scope,
                            carrier.scope_generation,
                            version.actor_local_id,
                            version.actor_local_generation,
                        )),
                        MovementLocalPosition {
                            x: version.position.x,
                            y: version.position.y,
                            floor: version.position.floor,
                        },
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// VIS-3 (MOVE-RL-11 §4.2, D524): every entity this Channel shows in
    /// `WORLD_SPATIAL_VISIBILITY` under the pinned Movement context, read in one owner work item:
    /// committed present players, live creatures and placed NPCs. Corpses wait on their item binding (D3-7).
    /// Read-only: a value snapshot of the existing `slots`, never an authority token.
    pub fn visible_entities(&self) -> VisibleRuntimeEntities {
        // Only the occupied slots (Codex 4178196302): never a scan of the whole capacity.
        self.visible_entities_of(
            self.carrier
                .occupied
                .iter()
                .filter_map(|index| usize::try_from(*index).ok()),
        )
    }

    /// The part of [`Self::visible_entities`] at most `reach` columns and rows from `centre`, on
    /// every floor: a question about one screen does not visit the World's creatures.
    pub fn visible_entities_near(
        &self,
        centre: MovementLocalPosition,
        reach: u16,
    ) -> VisibleRuntimeEntities {
        let centre = LocalPosition {
            x: centre.x,
            y: centre.y,
            floor: centre.floor,
        };
        self.visible_entities_of(self.carrier.slots.indexes_near(
            self.pinned_position_context(),
            centre,
            reach,
        ))
    }

    /// A view that shows the entity `identity` names whenever [`Self::visible_entities`] does,
    /// for a question about that one entity only: the actors around `viewer` and, from anywhere,
    /// the one with that identity.
    pub fn visible_entities_naming(
        &self,
        viewer: ExactActorRef,
        identity: [u8; 16],
    ) -> VisibleRuntimeEntities {
        let mut view = self
            .read_movement_actor_position(viewer)
            .map(|at| self.visible_entities_near(at.position(), NAMED_NEAR_REACH))
            .unwrap_or_default();
        if let Some(actor) = self.placed_actor_named(identity)
            && !view
                .players
                .iter()
                .chain(&view.creatures)
                .chain(&view.settling_creatures)
                .chain(&view.npcs)
                .any(|entry| entry.actor == actor)
        {
            let named = self.visible_entities_of(slot_index(actor).into_iter());
            view.players.extend(named.players);
            view.creatures.extend(named.creatures);
            view.settling_creatures.extend(named.settling_creatures);
            view.npcs.extend(named.npcs);
        }
        view
    }

    /// The player, creature or NPC of this scope whose placement identity is `identity`, as long
    /// as its slot holds it. An identity not read before asks the slots filled since for theirs.
    pub fn placed_actor_named(&self, identity: [u8; 16]) -> Option<ExactActorRef> {
        let slots = &self.carrier.slots;
        let mut names = slots.identities();
        names.follow(self.carrier.scope_generation.get(), slots.len());
        if names.named(&identity).is_none() {
            for (index, slot) in slots.iter().enumerate() {
                self.learn_name(&mut names, index, slot);
            }
        }
        let (index, generation) = names.named(&identity)?;
        let held = slots.get(index).and_then(Slot::placed_generation)?;
        (held == generation).then(|| self.slot_actor(index, generation))?
    }

    /// Reads the identities of up to `count` slots ahead of a question, so that the first question
    /// does not read a whole World's at once. Call it once per turn.
    pub fn learn_actor_names(&self, count: usize) {
        let slots = &self.carrier.slots;
        let mut names = slots.identities();
        names.follow(self.carrier.scope_generation.get(), slots.len());
        for index in names.next_slots(count) {
            if let Some(slot) = slots.get(index) {
                self.learn_name(&mut names, index, slot);
            }
        }
    }

    fn learn_name(&self, names: &mut slot_store::IdentityIndex, index: usize, slot: &Slot) {
        if let Some(generation) = slot.placed_generation()
            && let Some(actor) = self.slot_actor(index, generation)
        {
            names.learn(index, generation, || actor.placement_identity());
        }
    }

    fn slot_actor(&self, index: usize, generation: u64) -> Option<ExactActorRef> {
        let local = u32::try_from(index).ok()?.checked_add(1)?;
        Some(ExactActorRef(ActorRef::from_scoped_owner_parts(
            self.carrier.runtime_scope,
            self.carrier.scope_generation,
            ActorLocalId(local),
            ActorLocalGeneration(generation),
        )))
    }

    /// The players and NPCs of [`Self::visible_entities`]; its creature lists stay empty.
    pub fn visible_players_and_npcs(&self) -> VisibleRuntimeEntities {
        let slots = &self.carrier.slots;
        self.visible_entities_of(slots.player_indexes().chain(slots.npc_indexes()))
    }

    /// Whether a live creature stands on `cell`.
    pub fn live_creature_on(&self, cell: MovementLocalPosition) -> Result<bool, CarrierError> {
        let context = self.pinned_position_context();
        let place = LocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        };
        for (_, slot) in self.carrier.slots.slots_at(context, place) {
            if let Slot::CreatureOccupied {
                health,
                position: Some(position),
                ..
            } = slot
                && *health > 0
            {
                if position.context != context {
                    return Err(CarrierError::PositionContextMismatch);
                }
                if position.position == place {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// The live placed creatures whose definition key `wanted` accepts, in slot order.
    pub fn live_creatures_with_key(&self, wanted: impl Fn(&str) -> bool) -> Vec<ExactActorRef> {
        let context = self.pinned_position_context();
        self.carrier
            .slots
            .iter()
            .filter_map(|slot| match slot {
                Slot::CreatureOccupied {
                    health,
                    position: Some(version),
                    companion: Some(state),
                    ..
                } if *health > 0
                    && version.context == context
                    && wanted(&state.policy.definition_key) =>
                {
                    Some(ExactActorRef(ActorRef::from_scoped_owner_parts(
                        self.carrier.runtime_scope,
                        self.carrier.scope_generation,
                        version.actor_local_id,
                        version.actor_local_generation,
                    )))
                }
                _ => None,
            })
            .collect()
    }

    fn visible_entities_of(&self, indexes: impl Iterator<Item = usize>) -> VisibleRuntimeEntities {
        let context = self.pinned_position_context();
        let carrier = &self.carrier;
        let actor = |version: &VersionedPosition| VisibleRuntimeActor {
            actor: ExactActorRef(ActorRef::from_scoped_owner_parts(
                carrier.runtime_scope,
                carrier.scope_generation,
                version.actor_local_id,
                version.actor_local_generation,
            )),
            generation: version.actor_local_generation.0,
            position: MovementLocalPosition {
                x: version.position.x,
                y: version.position.y,
                floor: version.position.floor,
            },
            revision: version.revision,
        };
        let mut visible = VisibleRuntimeEntities::default();
        for slot in indexes.filter_map(|index| carrier.slots.get(index)) {
            match slot {
                Slot::Occupied {
                    game_session_id: Some(_),
                    committed: true,
                    position: Some(version),
                    ..
                } if version.context == context => visible.players.push(actor(version)),
                Slot::CreatureOccupied {
                    health,
                    position: Some(version),
                    ..
                } if *health > 0 && version.context == context => {
                    visible.creatures.push(actor(version));
                }
                Slot::CreatureOccupied {
                    health: 0,
                    position: Some(version),
                    committed,
                    ..
                } if version.context == context && committed.lethal().is_some() => {
                    let exact = actor(version);
                    if !carrier.is_native_summon(exact.actor)
                        && (carrier
                            .native_deaths
                            .iter()
                            .any(|death| death.actor() == exact.actor)
                            || !carrier.corpse_projections.contains(exact.actor))
                    {
                        visible.settling_creatures.push(exact);
                    }
                }
                Slot::NpcOccupied {
                    position: version,
                    hireling: None,
                    ..
                } if version.context == context => visible.npcs.push(actor(version)),
                _ => {}
            }
        }
        visible
    }
}

impl ChannelActorCarrier {
    test_support_pub! {
        fn current_owner_combat_death<'a>(
            &'a mut self,
            continuity: &'a NamespaceContinuityGuard,
        ) -> CurrentOwnerCombatDeath<'a> {
            CurrentOwnerCombatDeath {
                carrier: self,
                continuity,
            }
        }
    }
    test_support_pub! {
        fn current_owner_exact_commit<'a>(
            &'a mut self,
            continuity: &'a NamespaceContinuityGuard,
        ) -> CurrentOwnerExactActorCommit<'a> {
            self.current_owner_exact_commit_at(continuity, None)
        }
    }
    test_support_pub! {
        fn current_owner_exact_commit_at<'a>(
            &'a mut self,
            continuity: &'a NamespaceContinuityGuard,
            now_ms: Option<u64>,
        ) -> CurrentOwnerExactActorCommit<'a> {
            CurrentOwnerExactActorCommit {
                owner_cycle: None,
                content: None,
                raid_spawns: None,
                carrier: self,
                continuity,
                now_ms,
                now_us: None,
            }
        }
    }
    test_support_pub! {
        fn current_owner_exact_lookup<'a>(
            &'a self,
            continuity: &'a NamespaceContinuityGuard,
        ) -> CurrentOwnerExactActorLookup<'a> {
            CurrentOwnerExactActorLookup {
                carrier: self,
                continuity,
            }
        }
    }
}

impl ChannelRuntimeV1 {
    /// Complete current census, bounded by this owner's admitted carrier capacity.
    /// Unrelated creatures never exhaust a caller-selected perception budget.
    pub fn current_live_creature_census(&self) -> Result<Vec<ExactActorRef>, CarrierError> {
        self.current_live_creature_candidates(self.carrier.slots.len())
    }

    /// The members of `cells` a live creature stands on. Only the asked cells are read, so a
    /// caller that asks about a few fixed cells on every owner turn does not pay for a World census.
    pub fn live_creature_cells_among(
        &self,
        cells: &[MovementLocalPosition],
    ) -> Result<Vec<MovementLocalPosition>, CarrierError> {
        let mut found = Vec::new();
        for cell in cells {
            if !found.contains(cell) && self.live_creature_on(*cell)? {
                found.push(*cell);
            }
        }
        Ok(found)
    }

    /// Read the existing current carrier, not timer enrollment. The explicit candidate budget
    /// refuses a partial census; geometry/hostility qualification still belongs to perception.
    pub fn current_live_creature_candidates(
        &self,
        limit: usize,
    ) -> Result<Vec<ExactActorRef>, CarrierError> {
        let context = self.pinned_position_context();
        let mut out = Vec::new();
        for (i, slot) in self.carrier.slots.iter().enumerate() {
            let Slot::CreatureOccupied {
                generation,
                health,
                position: Some(position),
                ..
            } = slot
            else {
                continue;
            };
            if *health <= 0 {
                continue;
            }
            if position.context != context {
                return Err(CarrierError::PositionContextMismatch);
            }
            if out.len() >= limit {
                return Err(CarrierError::AllocationFailed);
            }
            out.try_reserve(1)
                .map_err(|_| CarrierError::AllocationFailed)?;
            out.push(ExactActorRef(ActorRef::from_scoped_owner_parts(
                self.carrier.runtime_scope,
                self.carrier.scope_generation,
                ActorLocalId((i + 1) as u32),
                ActorLocalGeneration(*generation),
            )));
        }
        Ok(out)
    }
    /// Position Combat targets every creature on the tile. This bounded self subset is legal
    /// only when the actual carrier proves no OTHER positioned actor occupies that cell.
    /// Unqualified/dead/temporarily uncontrolled other actors conservatively veto, never vanish.
    pub fn is_sole_current_actor_on_cell(
        &self,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        let index = self.carrier.validate_ref(&self.continuity, actor.0)?;
        let snapshot = self.read_actor_position(actor)?;
        if snapshot.context() != self.pinned_movement_context() {
            return Err(CarrierError::PositionContextMismatch);
        }
        let cell = snapshot.position();
        if self.position_occupied_by_other(actor, cell)? {
            return Ok(false);
        }
        let place = LocalPosition {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        };
        let context = self.pinned_position_context();
        for (i, slot) in self.carrier.slots.slots_at(context, place) {
            if i == index {
                continue;
            }
            let p = match slot {
                Slot::Occupied {
                    position: Some(p), ..
                }
                | Slot::CreatureOccupied {
                    position: Some(p), ..
                } => p,
                _ => continue,
            };
            if p.position.x == cell.x && p.position.y == cell.y && p.position.floor == cell.floor {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
