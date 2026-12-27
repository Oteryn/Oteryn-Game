impl ComposedFreshAdmission<'_, '_, '_> {
    /// Live trade reservations of the shooter's launcher and projectile.
    pub(super) fn shooter_items_free(
        &self,
        session: GameSessionId,
        selected: &SelectedSwing,
    ) -> bool {
        selected.weapon.ranged.as_ref().is_some_and(|ranged| {
            self.states.player_trades.allows_combat_write(
                session,
                std::iter::once(ranged.weapon.item_instance_id)
                    .chain(ranged.projectile.iter().map(|item| item.item_instance_id)),
            )
        })
    }

    /// Whether a shot may still hit `target`: a live creature, or a present, live and visible
    /// player outside a trade that holds combat writes.
    pub(super) fn shot_may_hit(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        shooter: ExactActorRef,
        target: ExactActorRef,
    ) -> bool {
        runtime.contains_live_creature(target)
            || runtime
                .present_player_lease(target)
                .is_ok_and(|(session, _)| {
                    self.states.player_trades.allows_combat_write(session, [])
                        && !states.is_dead(target)
                        && states
                            .get(runtime, target, session)
                            .is_some_and(|state| state.vitals().health != 0)
                        && !states.player_hidden_from(runtime, shooter, target, self.owner_now())
                })
    }

    /// Reads the PvP legality of the players this shot would hit. The caller holds no runtime or
    /// spell-state guard. `false` refuses the shot before any cost: the aimed player is illegal
    /// or could not be read.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn read_shot_players(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        command: CommandRef,
        modes: oteryn_protocol_oteryn::pvp_expert::ExpertFightModes,
        attempt: &PendingShot,
        players: &mut ShotPlayers,
        equipment: &super::drain::PvpEquipment,
    ) -> impl std::future::Future<Output = bool> {
        Box::pin(async move {
            for (actor, player) in std::mem::take(&mut players.prepared) {
                let aimed = players.aimed == Some(actor);
                let struck = matches!(
                    &attempt.impact,
                    ShotImpact::Area(targets) if targets.contains(&actor)
                );
                if !aimed && !struck {
                    continue;
                }
                let legal = matches!(
                    self.read_pvp_target(
                        permit,
                        room,
                        command,
                        modes,
                        &player,
                        equipment.get(&actor.placement_identity()),
                        #[cfg(test)]
                        super::super::pvp_live::faults::EquipmentCheckpoint::PreSwing,
                    )
                    .await,
                    Ok(Some(_))
                );
                if legal {
                    players.prepared.push((actor, player));
                } else if aimed {
                    return false;
                }
            }
            true
        })
    }

    /// Commits the item cost of one shot. The caller holds no runtime or spell-state guard: the
    /// window alone keeps the attempt, and parks it in the lane when this future is dropped.
    pub(super) fn commit_ranged_shot(
        &self,
        window: &mut SpellCommitWindow<'_, PendingShot>,
    ) -> impl std::future::Future<Output = ShotPayment> {
        Box::pin(async move {
            let attempt = window.attempt();
            let (fence, request) = (attempt.fence, attempt.request.clone());
            let session = attempt.session;
            #[cfg(test)]
            if let Some(ShotReadPause {
                entered, resume, ..
            }) = PAUSE_SHOT_PAYMENT.with(|pause| {
                let mut pause = pause.borrow_mut();
                if pause.as_ref().is_some_and(|pause| pause.session == session) {
                    pause.take()
                } else {
                    None
                }
            }) {
                let _ = entered.send(());
                let _ = resume.await;
            }
            let spent = spent_ammunition(&request);
            let taken: Vec<_> = spent.iter().map(|spent| spent.item_instance_id).collect();
            // An earlier shot of this stack may not be saved yet. The next swing pays instead.
            let Some(writing) = self.states.server_item_write(
                session,
                super::super::owner_copy::Part::Worn,
                super::super::channel_journal::Unsaved::OvertakeAllBut(&taken),
            ) else {
                return ShotPayment::Refused;
            };
            let passes = crate::durability::track_holder_use(async {
                let result = self
                    .root
                    .commit_world_item_spell(
                        window,
                        self.character,
                        self.holder,
                        fence,
                        request,
                        None,
                        SpellFieldOrigin::System,
                    )
                    .await;
                (
                    result,
                    crate::durability::checkout_refusal_ended_attempt(false),
                )
            });
            let (result, refused) = passes.await;
            match result {
                Ok(_) => {
                    #[cfg(test)]
                    if LOSE_SHOT_ACK.with(|fault| {
                        if fault.get() != Some(session) {
                            return false;
                        }
                        fault.set(None);
                        true
                    }) {
                        return ShotPayment::Unknown;
                    }
                    if let Some(spent) = &spent {
                        writing.ammunition_spent(spent);
                        // The client's arrow count follows with the live inventory projection.
                        self.states.tutorial_sessions.inventory_changed(session);
                    }
                    ShotPayment::Paid
                }
                Err(_) if window.commit_called() => ShotPayment::Unknown,
                Err(_) if refused.is_some() => {
                    writing.never_ran();
                    ShotPayment::Refused
                }
                Err(_) => ShotPayment::Refused,
            }
        })
    }

    /// What a paid shot still does. No guard was held while it was paid, so the shooter and its
    /// targets are read again. The shot stays fired and paid in every case.
    ///
    /// `None` when the shooter died, left, changed its session or lease, is frozen by a pending
    /// write or holds the shot's items in a trade. A target that is gone, dead, out of reach or
    /// protected leaves an empty impact: a shot that hits nothing. The sight line is not read
    /// again, so a target that only stepped behind a wall is still hit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paid_shot_impact(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        staged: &StagedShot,
        attempt: &PendingShot,
        now: SemanticTimeMicros,
    ) -> Option<ShotImpact> {
        let (actor, session) = (attempt.actor, attempt.session);
        let ranged = selected.weapon.ranged.as_ref()?;
        let shooter = states.get(runtime, actor, session)?.vitals();
        if states.is_dead(actor)
            || shooter.health == 0
            || !shooter_holds(runtime, states, actor, session, attempt.fence)
            || !self.shooter_items_free(session, selected)
        {
            return None;
        }
        let reached = target_facts(runtime, room, actor, session, selected.target, now).is_ok_and(
            |mut facts| {
                let in_range = ranged
                    .ready(facts.distance, facts.present_and_visible, shooter.mana)
                    .is_ok();
                // As in the swing selection: the launcher's range replaces the melee reach.
                facts.distance = facts.distance.min(MELEE_RANGE);
                in_range && facts.validity() == TargetValidity::Valid
            },
        ) && self.shot_may_hit(runtime, states, actor, selected.target);
        Some(match &attempt.impact {
            ShotImpact::Refused => ShotImpact::Refused,
            _ if !reached => ShotImpact::Area(Vec::new()),
            ShotImpact::Ordinary => ShotImpact::Ordinary,
            ShotImpact::Area(targets) => {
                let standing = staged.area.map_or_else(Vec::new, |(arrow, _)| {
                    area_candidates(
                        entry,
                        runtime,
                        room,
                        staged.to.position(),
                        arrow.radius() + 1,
                        now,
                    )
                });
                ShotImpact::Area(
                    targets
                        .iter()
                        .copied()
                        .filter(|target| {
                            staged.candidates.iter().any(|candidate| {
                                candidate.0 == *target && standing.contains(candidate)
                            }) && self.shot_may_hit(runtime, states, actor, *target)
                        })
                        .collect(),
                )
            }
        })
    }

    pub(super) fn stage_ranged_shot(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        entry: &ActorAttack,
        selected: &SelectedSwing,
    ) -> Option<StagedShot> {
        let ranged = selected.weapon.ranged.as_ref()?;
        let before = states.get(runtime, entry.actor, entry.session)?.clone();
        let paid = before.after_weapon_shot(ranged.mana(), selected.swing.at.get())?;
        let from = runtime.read_actor_position(entry.actor).ok()?;
        let to = runtime.read_actor_position(selected.target).ok()?;
        let root = GameplayDecisionRoot::from_bytes(content.source_digest());
        let area = match ranged.scripted_arrow() {
            Some(arrow) if arrow.is_area() => {
                let offence = super::equipped_offence::attacker_offence(
                    states,
                    runtime,
                    entry.actor,
                    entry.session,
                );
                Some((
                    arrow,
                    ranged.hits_target(
                        entry,
                        selected,
                        from.position(),
                        to.position(),
                        &root,
                        &offence,
                    )?,
                ))
            }
            _ => None,
        };
        let candidates = area.map_or_else(Vec::new, |(arrow, _)| {
            area_candidates(
                entry,
                runtime,
                room,
                to.position(),
                arrow.radius() + 1,
                selected.swing.at,
            )
        });
        let projectile = if runtime.is_tibiadrome(entry.actor)
            && ranged
                .projectile
                .as_ref()
                .is_some_and(|p| p.item_instance_id != ranged.weapon.item_instance_id)
        {
            None
        } else {
            match ranged.consumption {
                Consumption::Always => ranged.projectile.clone(),
                Consumption::Never => None,
                Consumption::Break(chance) => {
                    let draw = swing_draw(
                        &root,
                        entry.actor,
                        selected.swing.lineage,
                        selected.ordinal,
                        b"break",
                        "attack.break",
                        0,
                        99,
                    )?;
                    if i64::from(chance) > draw {
                        ranged.projectile.clone()
                    } else {
                        None
                    }
                }
            }
        };
        Some(StagedShot {
            map: PreparedProjectileMap::new(room, runtime, objects).ok()?,
            from,
            to,
            before,
            paid,
            area,
            candidates,
            projectile,
            facts: native_combat_cast::ground_in_memory(runtime, states, room),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn prepare_ranged_shot(
        &self,
        permit: &SpellLanePermit,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        actor: ExactActorRef,
        session: GameSessionId,
        selected: &SelectedSwing,
        staged: &StagedShot,
    ) -> Option<PendingShot> {
        let ranged = selected.weapon.ranged.as_ref()?;
        #[cfg(test)]
        if let Some(ShotReadPause {
            entered, resume, ..
        }) = PAUSE_SHOT_READ.with(|pause| {
            let mut pause = pause.borrow_mut();
            if pause.as_ref().is_some_and(|pause| pause.session == session) {
                pause.take()
            } else {
                None
            }
        }) {
            let _ = entered.send(());
            let _ = resume.await;
        }
        let from = staged.from.position();
        let to = staged.to.position();
        // The proven copy of the equipment this weapon was read from holds its fence. The payment
        // and `StagedShot::current_for` check that fence again.
        let held = self
            .states
            .owner_copies
            .worn(session)
            .filter(|held| same_equipment(held.equipment(), &ranged.equipment))
            .map(|held| *held.fence());
        // Without ammunition, a blast or a cell to look through there is nothing to read.
        if let Some(fence) = held
            && staged.projectile.is_none()
            && staged.area.is_none()
            && sight_is_free(from, to)
        {
            return pending_shot(
                content,
                (actor, session),
                selected,
                staged,
                fence,
                (Vec::new(), ShotImpact::Ordinary),
            );
        }
        let unit = held.and_then(|fence| self.unit_in_memory(room, content, staged, &fence));
        if let Some(fence) = held
            && let Some(decided) = self
                .decide_shot_from_memory(
                    room,
                    content,
                    (actor, selected),
                    staged,
                    &fence,
                    unit.as_ref(),
                )
                .await
        {
            return pending_shot(content, (actor, session), selected, staged, fence, decided?);
        }
        let fence = match held {
            Some(fence) => fence,
            None => {
                let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
                    self.root.clone(),
                )
                .current_session_at(session)
                .await
                .ok()?
                .0;
                crate::gameplay_transport::item_fence_of(current)?
            }
        };
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                None
            }
        })?;
        let mut context = (self, permit, room, content, staged, selected);
        let equipment = ranged.equipment.clone();
        let command = selected.swing.lineage;
        let decided = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    use crate::durability::DurabilityError;
                    use crate::durability::character_equipment as equipment_owner;
                    use crate::durability::native_world_items::QualifiedItemDefinition;
                    let (owner, permit, room, content, staged, selected) = context;
                    let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                    let authority = items::assert_spell_item_authority_in_transaction(
                        &mut tx,
                        permit,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        command,
                        content.source_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    let actual = equipment_owner::read_current_equipment_in_transaction(
                        &mut tx,
                        owner.root,
                        owner.character,
                        owner.holder,
                        &fence,
                        content.source_digest(),
                    )
                    .await
                    .map_err(|_| DurabilityError::Unavailable)?;
                    if !same_equipment(&actual, &equipment) {
                        return Err(DurabilityError::Unavailable);
                    }
                    let mut reads = ShotReads::Stored {
                        tx: &mut tx,
                        authority: &authority,
                    };
                    if !staged.reaches(&mut reads, room).await? {
                        return Err(DurabilityError::Unavailable);
                    }
                    let skulled = matches!(staged.area, Some((ScriptedArrow::Burst, _)))
                        && crate::durability::pvp_live::read_expert_pvp_context_in_transaction(
                            &mut tx, owner.root, &authority,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?
                        .1;
                    let impact = if skulled {
                        // weapons.cpp:327,391: a false onUseWeapon still spends one.
                        ShotImpact::Refused
                    } else {
                        let mut reads = ShotReads::Stored {
                            tx: &mut tx,
                            authority: &authority,
                        };
                        staged
                            .strikes(&mut reads, room, content, actor, selected)
                            .await?
                    };
                    let mut operations = Vec::new();
                    if let Some(unit) = unit {
                        operations.push(SpellItemOperation::ConsumeInventory(unit));
                    } else if let Some(projectile) = &staged.projectile {
                        let policy = content
                            .item_policy(
                                &projectile.definition.production_key,
                                &projectile.definition.revision_ref,
                            )
                            .ok_or(DurabilityError::Unavailable)?;
                        let qualified = QualifiedItemDefinition::from_native_policy(policy)
                            .map_err(|_| DurabilityError::Unavailable)?;
                        let placement = staged
                            .map
                            .target(room, from)
                            .map_err(|_| DurabilityError::Unavailable)?
                            .placement(Vec::new());
                        let source = items::prepare_inventory_consumption_in_transaction(
                            &mut tx,
                            &authority,
                            &qualified,
                            1,
                            Some(projectile.item_instance_id),
                            &placement,
                        )
                        .await
                        .map_err(|_| DurabilityError::Unavailable)?;
                        let (_, remaining) = oteryn_gameplay_items::quick_loot::consume_one(
                            oteryn_gameplay_items::quick_loot::Ammunition {
                                key: projectile.item_instance_id,
                                kind: (),
                                quantity: projectile.quantity,
                            },
                        )
                        .ok_or(DurabilityError::Unavailable)?;
                        if source.state_revision != projectile.state_revision
                            || source.quantity_after != remaining
                            || source.quantity_before != projectile.quantity
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                        operations.push(SpellItemOperation::ConsumeInventory(source));
                    }
                    Ok((operations, impact))
                })
            })
            .await
            .ok()?;
        pending_shot(content, (actor, session), selected, staged, fence, decided)
    }

    pub(in crate::gameplay_transport) async fn resolve_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingShot,
    ) {
        // The lane owns the attempt before anything is awaited, including cancellation. No
        // runtime or spell-state guard is held until the receipt is known. The shooter may have
        // changed since the shot: the receipt decides the payment, never the current vitals.
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(a.session)
                .await
                .ok()
                .and_then(|(current, _)| crate::gameplay_transport::item_fence_of(current));
        let Some(fresh) = current else {
            window.park();
            return;
        };
        if fresh != a.fence {
            // Only the admission journal may advance a retained same-session connection.
            // A lease, session or scope replacement cannot acquire this old shot.
            let mut expected = a.fence;
            expected.connection_generation = fresh.connection_generation;
            if expected != fresh {
                window.park();
                return;
            }
            let Ok(character) = self
                .root
                .read_current_character(self.character, a.fence.character_id)
                .await
            else {
                window.park();
                return;
            };
            let original =
                crate::durability::character_progression::CurrentCharacterGameplayFence {
                    character_id: a.fence.character_id,
                    game_session_id: a.fence.game_session_id,
                    connection_generation: a.fence.connection_generation,
                    character_lease_generation: a.fence.character_lease_generation,
                    runtime_scope: a.fence.runtime_scope,
                    scope_ownership_generation: a.fence.scope_ownership_generation,
                    expected_character_revision: character.revision,
                };
            let Some(pass) = (match self.root.checkout_semantic_pass().checkout_outcome() {
                crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
                crate::durability::CheckoutOutcome::Busy(busy) => {
                    crate::gameplay_transport::flag_busy(busy);
                    None
                }
                crate::durability::CheckoutOutcome::Failed(error) => {
                    crate::gameplay_transport::report_checkout_failure(&error);
                    None
                }
            }) else {
                window.park();
                return;
            };
            let mut context = (self, window.permit());
            let command = a.request.command;
            let digest = a.request.catalog_digest;
            let proof = pass.run_with_context(&mut context, move |holder, deadline, context| Box::pin(async move {
                let (owner, permit) = context;
                let mut tx = items::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = items::assert_spell_item_authority_in_transaction(&mut tx, permit, owner.root, owner.character, owner.holder, &fresh, command, digest).await.map_err(|_| crate::durability::DurabilityError::Unavailable)?;
                crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(&mut tx, &authority, &original, &fresh).await
            })).await;
            if !matches!(proof, Ok(Some(proof)) if proof.matches(a.fence.connection_generation, fresh.connection_generation,
                command, fresh.character_id, fresh.character_lease_generation, fresh.runtime_scope, fresh.scope_ownership_generation.get()))
            {
                window.park();
                return;
            }
            window.attempt_mut().fence = fresh;
        }
        if self.states.owes_worn(a.session) {
            window.park();
            return;
        }
        let writing = self.states.server_item_write(
            a.session,
            super::super::owner_copy::Part::Worn,
            super::super::channel_journal::Unsaved::Overtake,
        );
        let result = self
            .root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                fresh,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await;
        if result.is_err() {
            window.park();
            return;
        }
        if let (Some(spent), Some(writing)) = (&spent_ammunition(&a.request), writing) {
            writing.ammunition_spent(spent);
            self.states.tutorial_sessions.inventory_changed(a.session);
        }
        let (runtime, mut states, _objects, mut attack) = self.lock_attack_owners().await;
        // Receipt reconciliation releases the item reservation. It never delivers a late hit.
        settle_shot_cost(
            &runtime,
            &mut states,
            &mut attack,
            window.install(),
            self.owner_now(),
        );
    }
}

/// Whether two reads hold the same equipment. The character revision also moves with writes that
/// change no item, such as an experience award.
fn same_equipment(actual: &EquipmentSnapshot, read: &EquipmentSnapshot) -> bool {
    actual.character == read.character
        && actual.content_digest == read.content_digest
        && actual.revision == read.revision
        && actual.combat_mode == read.combat_mode
        && actual.items == read.items
}

/// Whether no cell between two positions can block a shot.
fn sight_is_free(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    oteryn_gameplay_durability::durability::native_world_read::source_sight_steps(from, to)
        .is_ok_and(|cells| cells.iter().all(|(_, exempt)| *exempt))
}

/// The ammunition one shot takes from the shooter.
fn spent_ammunition(
    request: &SpellItemTransactionRequest,
) -> Option<crate::durability::spell_items_abi::DurableInventoryConsumption> {
    request
        .operations
        .iter()
        .find_map(|operation| match operation {
            SpellItemOperation::ConsumeInventory(spent) => Some(spent.clone()),
            _ => None,
        })
}

/// One decided shot with its cost, ready to be paid.
fn pending_shot(
    content: &NativeGameplayState,
    (actor, session): (ExactActorRef, GameSessionId),
    selected: &SelectedSwing,
    staged: &StagedShot,
    fence: CurrentCharacterItemFence,
    (operations, impact): DecidedShot,
) -> Option<PendingShot> {
    Some(PendingShot {
        actor,
        session,
        fence,
        request: SpellItemTransactionRequest {
            swing_ordinal: Some(selected.ordinal),
            command: selected.swing.lineage,
            spell: selected.weapon.ranged.as_ref()?.weapon.definition.clone(),
            catalog_digest: content.source_digest(),
            transaction_id: crate::operator_files::uuid_v7().ok()?,
            event_id: crate::operator_files::uuid_v7().ok()?,
            cost: cost_binding(&staged.before, &staged.paid),
            caster_origin: Some(SourceCasterOrigin {
                actor,
                character_lease_generation: fence.character_lease_generation,
            }),
            operations,
            companion: None,
            direct_companion: None,
        },
        mana: staged
            .before
            .vitals()
            .mana
            .saturating_sub(staged.paid.vitals().mana),
        impact,
        in_flight: None,
    })
}

/// Opens the commit window of a claimed shot. From here the attempt owns the claim.
pub(super) fn open_shot_window(
    permit: &mut SpellLanePermit,
    mut attempt: PendingShot,
    claim: Arc<()>,
) -> SpellCommitWindow<'_, PendingShot> {
    attempt.in_flight = Some(claim);
    permit.open_commit_window(attempt, park)
}

/// Installs the cost of a shot that consumes no item, in the owner turn that rechecked it. The
/// cost is taken from the live state, never from the staged copy: hits and the list of the Channel
/// move the training without a new revision, and the copy would take that back.
pub(super) fn install_free_shot(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attempt: PendingShot,
    now: SemanticTimeMicros,
) -> Option<ShotImpact> {
    let next = states
        .get(runtime, attempt.actor, attempt.session)?
        .after_weapon_shot(attempt.mana, now.get())?;
    states
        .commit(runtime, attempt.actor, attempt.session, next)
        .then_some(attempt.impact)
}

/// Installs the durable cost of a shot and ends its claim. The shooter's state may have moved
/// while the payment ran, so the live state takes the cost as its own successor. A dead or
/// absent shooter has nothing left to settle.
pub(super) fn settle_shot_cost(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    mut attempt: PendingShot,
    now: SemanticTimeMicros,
) {
    drop(attempt.in_flight.take());
    let (actor, session) = (attempt.actor, attempt.session);
    states
        .analyser
        .supplies(actor, session, &attempt.request.operations);
    let next = states
        .get(runtime, actor, session)
        .and_then(|current| current.after_weapon_shot(attempt.mana, now.get()));
    if let Some(next) = next {
        states.commit(runtime, actor, session, next);
    }
    // The ammunition changed: a weapon read that raced the payment must not be stored either.
    attack.forget_weapon(actor, session);
}
