impl ComposedFreshAdmission<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn pay_prepared_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        attempt: PendingShot,
        entry: &mut ActorAttack,
        selected: &super::drain::SelectedSwing,
        equipment: Option<&super::super::pvp_live::StagedPvpEquipment>,
    ) -> Option<ShotImpact> {
        // The projectile read may have waited behind another writer. Recheck
        // live trade reservations and timed PvP restrictions before either cost.
        let ranged = selected.weapon.ranged.as_ref()?;
        let items = std::iter::once(ranged.weapon.item_instance_id)
            .chain(ranged.projectile.iter().map(|item| item.item_instance_id));
        if !self
            .states
            .player_trades
            .allows_combat_write(entry.session, items)
        {
            return None;
        }
        if !runtime.contains_live_creature(selected.target) {
            let (session, _) = runtime.present_player_lease(selected.target).ok()?;
            if !self.states.player_trades.allows_combat_write(session, []) {
                return None;
            }
            self.pvp_target_legal(
                permit,
                runtime,
                states,
                room,
                objects,
                entry.actor,
                selected.target,
                selected.swing.lineage,
                oteryn_protocol_oteryn::pvp_expert::ExpertFightModes {
                    modes: entry.modes,
                    expert: entry.expert_mode,
                },
                equipment,
                #[cfg(test)]
                super::super::pvp_live::faults::EquipmentCheckpoint::PreSwing,
            )
            .await
            .ok()??;
        }
        if attempt.request.operations.is_empty() {
            return states
                .commit(runtime, attempt.actor, attempt.session, attempt.paid)
                .then_some(attempt.impact);
        }
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        match self
            .root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                a.fence,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await
        {
            Ok(_) => {
                #[cfg(test)]
                if LOSE_SHOT_ACK.with(|fault| {
                    if fault.get() != Some(a.session) {
                        return false;
                    }
                    fault.set(None);
                    true
                }) {
                    window.park();
                    return None;
                }
                let attempt = window.install();
                states.analyser.supplies(
                    attempt.actor,
                    attempt.session,
                    &attempt.request.operations,
                );
                if !states.commit(runtime, attempt.actor, attempt.session, attempt.paid) {
                    return None;
                }
                entry.weapon = None;
                Some(attempt.impact)
            }
            Err(_) => {
                if !window.commit_called() {
                    window.release();
                }
                // An unknown commit parks the entire attempt through the existing lane.
                None
            }
        }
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
            Some(arrow @ (ScriptedArrow::Burst | ScriptedArrow::Diamond)) => {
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
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(self.root.clone())
                .current_session_at(session)
                .await
                .ok()?
                .0;
        let fence = crate::gameplay_transport::item_fence_of(current)?;
        let from = staged.from.position();
        let to = staged.to.position();
        let root = GameplayDecisionRoot::from_bytes(content.source_digest());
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
        let mut context = (self, permit, room, content, staged);
        let equipment = ranged.equipment.clone();
        let command = selected.swing.lineage;
        let ordinal = selected.ordinal;
        let (operations, impact) = pass
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    use crate::durability::DurabilityError;
                    use crate::durability::character_equipment as equipment_owner;
                    use crate::durability::native_world_items::QualifiedItemDefinition;
                    let (owner, permit, room, content, staged) = context;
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
                    if actual != equipment {
                        return Err(DurabilityError::Unavailable);
                    }
                    use oteryn_gameplay_durability::durability::native_world_read::source_sight_steps;
                    for (cell, exempt) in source_sight_steps(from, to)
                        .map_err(|_| DurabilityError::Unavailable)?
                    {
                        if !exempt
                            && staged.tile(&mut tx, &authority, room, cell).await?
                                .is_none_or(|(tile, _)| tile.projectile)
                        {
                            return Err(DurabilityError::Unavailable);
                        }
                    }
                    let impact = if let Some((arrow, hit)) = staged.area {
                        if arrow == ScriptedArrow::Burst
                            && crate::durability::pvp_live::read_expert_pvp_context_in_transaction(
                                &mut tx, owner.root, &authority,
                            )
                            .await
                            .map_err(|_| DurabilityError::Unavailable)?
                            .1
                        {
                            // weapons.cpp:327,391: a false onUseWeapon still spends one.
                            ShotImpact::Refused
                        } else {
                            let center = if hit
                                || from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= 1
                            {
                                to
                            } else {
                                let mut landings = Vec::new();
                                for (dx, dy) in MISS_OFFSETS {
                                    let (Some(x), Some(y)) =
                                        (to.x.checked_add(dx), to.y.checked_add(dy))
                                    else {
                                        continue;
                                    };
                                    let candidate = MovementLocalPosition { x, y, ..to };
                                    let tile =
                                        staged.tile(&mut tx, &authority, room, candidate).await?;
                                    if missile_can_land(tile) {
                                        landings.push(candidate);
                                    }
                                }
                                if landings.is_empty() {
                                    to
                                } else {
                                    let pick = swing_draw(
                                        &root,
                                        actor,
                                        command,
                                        ordinal,
                                        b"miss-tile",
                                        "attack.miss-tile",
                                        0,
                                        landings.len() as i64 - 1,
                                    )
                                    .and_then(|index| usize::try_from(index).ok())
                                    .ok_or(DurabilityError::Unavailable)?;
                                    landings[pick]
                                }
                            };
                            // Crystal AreaCombat::getList evaluates sight from the cell
                            // immediately toward the caster from the impact center.
                            let (dx, dy) = (from.x - center.x, from.y - center.y);
                            let sight_origin = MovementLocalPosition {
                                x: center.x + if dx.abs() >= dy.abs() { dx.signum() } else { 0 },
                                y: center.y + if dy.abs() >= dx.abs() { dy.signum() } else { 0 },
                                ..center
                            };
                            let mut targets = Vec::new();
                            'targets: for &(actor, at) in &staged.candidates {
                                if center.x.abs_diff(at.x).max(center.y.abs_diff(at.y))
                                    > arrow.radius()
                                    || !arrow.affects(center, at)
                                {
                                    continue;
                                }
                                let Some((tile, _)) =
                                    staged.tile(&mut tx, &authority, room, at).await?
                                else {
                                    continue;
                                };
                                if !tile.present
                                    || tile.projectile
                                    || tile.protection
                                    || tile.floor_change
                                {
                                    continue;
                                }
                                for (step, exempt) in source_sight_steps(sight_origin, at)
                                    .map_err(|_| DurabilityError::Unavailable)?
                                {
                                    if !exempt
                                        && staged.tile(&mut tx, &authority, room, step).await?
                                            .is_none_or(|(tile, _)| tile.projectile)
                                    {
                                        continue 'targets;
                                    }
                                }
                                targets.push(actor);
                            }
                            ShotImpact::Area(targets)
                        }
                    } else {
                        ShotImpact::Ordinary
                    };
                    let mut operations = Vec::new();
                    if let Some(projectile) = &staged.projectile {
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
        Some(PendingShot {
            actor,
            session,
            fence,
            request: SpellItemTransactionRequest {
                swing_ordinal: Some(selected.ordinal),
                command,
                spell: ranged.weapon.definition.clone(),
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
            before: staged.before.clone(),
            paid: staged.paid.clone(),
            impact,
        })
    }

    pub(in crate::gameplay_transport) async fn resolve_ranged_shot(
        &self,
        permit: &mut SpellLanePermit,
        attempt: PendingShot,
    ) {
        // The lane owns the attempt before either lock is awaited, including cancellation.
        let mut window = permit.open_commit_window(attempt, park);
        let runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        let a = window.attempt().clone();
        let same = states
            .get(&runtime, a.actor, a.session)
            .is_some_and(|state| {
                state.revision() == a.before.revision() && state.vitals() == a.before.vitals()
            });
        if !same {
            window.park();
            return;
        }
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
        let mut attack = self.states.attack.lock().await;
        let attempt = window.install();
        states
            .analyser
            .supplies(attempt.actor, attempt.session, &attempt.request.operations);
        // Receipt reconciliation releases the item reservation. It never delivers a late hit.
        if states.commit(&runtime, attempt.actor, attempt.session, attempt.paid)
            && let Some(index) = attack.index(attempt.actor, attempt.session)
        {
            let entry = &mut attack.entries[index];
            entry.weapon = None;
        }
    }
}
