use super::*;
use crate::durability::login_entry_state::{EntryGrants, EntryState};
use crate::durability::login_reads::LoginFacts;

/// Whether the last session left inside a fight that still blocks the Character.
fn fight_stored(
    saved: Option<&crate::durability::character_condition_snapshot::CharacterConditionSnapshot>,
    now: std::time::Instant,
) -> bool {
    saved
        .and_then(|saved| saved.pve_logout_deadline)
        .is_some_and(|deadline| deadline > now)
}

/// Whether `cell` is one that a placement at `target` selects.
fn stands_at(
    target: crate::foundation::MovementLocalPosition,
    cell: crate::foundation::MovementLocalPosition,
) -> bool {
    crate::foundation::ChannelRuntimeV1::placement_fallback_cells(target).any(|near| near == cell)
}

/// Proofs of a loaded state that leave the spell lane open before a login keeps it.
const OPEN_LANE_PROOFS: u32 = 3;

/// The longest time one proof keeps the spell lane; it covers two short reads.
const LANE_PROOF_TURN: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether the test wants this ask under the kept lane to find the connection busy.
#[cfg(test)]
fn proof_refused() -> bool {
    FIRST_ENTRY_LANE
        .try_with(|probe| {
            let left = probe.refusals.get();
            probe.refusals.set(left.saturating_sub(1));
            left > 0
        })
        .unwrap_or(false)
}

/// The pause between two asks for a busy connection while a proof keeps the spell lane.
const LANE_PROOF_PAUSE: std::time::Duration = std::time::Duration::from_millis(10);

/// One proof read. With the lane open it waits for the connection within `budget`. Whoever keeps
/// the lane may not queue for the connection, so there a busy one is asked again until the lane
/// turn ends. `None` when the proof did not end in its lane turn.
async fn proof_within<T, F, Fut>(
    budget: &AdmissionRetryBudget<'_>,
    ends: Option<tokio::time::Instant>,
    stage: &'static str,
    mut step: F,
) -> Option<Result<T, crate::durability::DurabilityError>>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, crate::durability::DurabilityError>>,
{
    let Some(ends) = ends else {
        return Some(budget.retry_durability(stage, step).await);
    };
    let proof = async {
        loop {
            #[cfg(test)]
            let asked = if proof_refused() {
                Err(crate::durability::DurabilityError::RootNotReady)
            } else {
                step().await
            };
            #[cfg(not(test))]
            let asked = step().await;
            match asked {
                Err(error) if error.is_holder_unavailable() => {
                    tokio::time::sleep(LANE_PROOF_PAUSE).await;
                }
                proven => return proven,
            }
        }
    };
    tokio::time::timeout_at(ends, proof).await.ok()
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// [`Self::initialize_first_entry`], repeated from fresh reads while it is refused before
    /// the Channel-owner write: on a busy holder under `budget` (NODEBOOT-1), on stale authority
    /// for at most [`RECONCILE_ATTEMPTS`] rounds. A refused round wrote no runtime state.
    pub(in crate::gameplay_transport) async fn enter_committed_actor(
        &self,
        budget: &AdmissionRetryBudget<'_>,
        request: &FreshAdmissionCommitRequestV1,
        game_session_id: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        actor: ExactActorRef,
    ) -> (
        FirstEntryOutcome,
        Option<CurrentCharacterItemFence>,
        Option<last_position::AdmissionPosition>,
    ) {
        // Start the authenticated account's pull before Wheel can restore saved pools.
        let premium_entry = super::super::store::uuid_bytes(&request.binding().account_id)
            .filter(|account| self.session_account(game_session_id) != Some(*account))
            .map(|account| self.register_pending_premium(account, game_session_id));
        #[cfg(test)]
        if let Ok(barrier) = FRESH_ENTRY_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.resolving.notify_one();
            barrier.writer_locked.notified().await;
        }
        let phase = EntryPhase::default();
        let result = enter_with_retry(budget, &phase, async || {
            self.initialize_first_entry_traced(
                request,
                game_session_id,
                transport,
                actor,
                &phase,
                budget,
            )
            .await
        })
        .await;
        if let Some(entry) = premium_entry {
            entry.retain();
        }
        result
    }

    #[cfg(test)]
    pub(in crate::gameplay_transport) async fn initialize_first_entry(
        &self,
        request: &FreshAdmissionCommitRequestV1,
        game_session_id: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        actor: ExactActorRef,
    ) -> EntryResult {
        let budget = AdmissionRetryBudget::for_root(&game_session_id, self.root);
        let phase = EntryPhase::default();
        let result = self
            .initialize_first_entry_traced(
                request,
                game_session_id,
                transport,
                actor,
                &phase,
                &budget,
            )
            .await;
        if !matches!(
            result.0,
            FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
        ) {
            eprintln!("FIRST_ENTRY outcome={:?} phase={}", result.0, phase.name());
        }
        result
    }

    /// Immediately before the position write, resolve independently current
    /// authority (#935): the current GameSession, the current Character guard
    /// (owner, World, eligibility, lease generation and holder) and the current
    /// assignment of this runtime. The immutable request supplies only the
    /// expected values those current reads are compared against. A positioned
    /// actor also gets its session's item fence (C2), from that current read.
    async fn initialize_first_entry_traced(
        &self,
        request: &FreshAdmissionCommitRequestV1,
        game_session_id: GameSessionId,
        transport: AuthenticatedTransportRefV1,
        actor: ExactActorRef,
        phase: &EntryPhase,
        budget: &AdmissionRetryBudget<'_>,
    ) -> (
        FirstEntryOutcome,
        Option<CurrentCharacterItemFence>,
        Option<last_position::AdmissionPosition>,
    ) {
        #[cfg(test)]
        let stage = |name: &str| {
            if std::env::var_os("OTERYN_SEAM_SPELL_MANIFEST").is_some() {
                eprintln!("SEAM_EVIDENCE spell_first_entry stage={name}");
            }
        };
        #[cfg(test)]
        let _ = FIRST_ENTRY_LANE.try_with(|probe| probe.loads.set(probe.loads.get() + 1));
        #[cfg(test)]
        stage("resolve_session");
        phase.set("resolve_session");
        let store = FreshAdmissionStore::from_root(self.root.clone());
        let current = match budget
            .retry_durability("entry", async || {
                store.observe_committed_admission(request.operation()).await
            })
            .await
        {
            Ok(Some(current)) => current,
            Ok(None) => return (FirstEntryOutcome::RefusedStaleAuthority, None, None),
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        };
        #[cfg(test)]
        if let Ok(barrier) = FRESH_ENTRY_BARRIER.try_with(std::sync::Arc::clone) {
            barrier.finished_resolving.notify_one();
            barrier.writer_released.notified().await;
            // Keep the release signal available if first entry retries later.
            barrier.writer_released.notify_one();
        }
        phase.set("reserve_precondition");
        match self.observed_assignment_precondition().await {
            Ok(true) => {}
            Ok(false) => return (FirstEntryOutcome::RefusedStaleAuthority, None, None),
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        }
        // SPELL-D8 §8.2: a new runtime actor loads the durable Harmony and remaining forced
        // Serene time, read before the Channel-owner lock; a failed or corrupt load fails closed.
        let character_id =
            match domain::CharacterId::from_bytes(*current.commit().character_id().as_bytes()) {
                Ok(character_id) => character_id,
                Err(error) => return phase.unavailable(format_args!("{error:?}")),
            };
        phase.set("conditions");
        // One snapshot for everything the actor restores. It is data, not authority: the
        // session, the Character and the assignment are proven again below.
        let login_facts = budget
            .retry_durability("entry", async || {
                let mut step = "conditions";
                let read = self
                    .root
                    .read_login_facts(self.character, character_id, self.world_id, &mut step)
                    .await;
                phase.set(step);
                read
            })
            .await;
        let LoginFacts {
            conditions: saved_conditions,
            gourmet,
            daily_streak,
            cast_inputs,
            known_spells: learned,
            monk,
            stamina_minutes: stamina,
            stance,
            interpretation,
        } = match login_facts {
            Ok(facts) => facts,
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        };
        phase.set("cast_facts");
        let (facts, character_revision) =
            match spell_character_facts::cast_facts(character_id, &cast_inputs) {
                spell_character_facts::CastFactsLoad::Ready {
                    facts,
                    character_revision,
                }
                | spell_character_facts::CastFactsLoad::NoVocation {
                    facts,
                    character_revision,
                } => (facts, character_revision),
                spell_character_facts::CastFactsLoad::Unavailable => {
                    return phase.unavailable("cast_facts_snapshot_rejected");
                }
            };
        #[cfg(test)]
        stage("character_facts_loaded");
        let monk = super::super::monk_save::monk_values_of(
            facts.vocation,
            (monk.harmony(), monk.serene_forced_remaining_micros()),
        );
        let native = self
            .active_generation
            .and_then(|active| active.native_gameplay());
        phase.set("build");
        let Some(fence) = item_fence_of(current) else {
            return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
        };
        let combat_build = match self.load_admission_combat_build(budget, fence, None).await {
            Ok(snapshot) => snapshot,
            Err(AdmissionRefusal::Unavailable) => {
                return phase.unavailable("combat build unavailable");
            }
            Err(_) => return (FirstEntryOutcome::RefusedStaleAuthority, None, None),
        };
        let mut entry_state = EntryState::default();
        if let Some(native) = native {
            // Equipment also checks interpretation, but reports a generic durability failure.
            // Classify the stale starter authority before asking the equipment owner to write.
            phase.set("interpretation");
            let Some(interpretation) = interpretation else {
                return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
            };
            let newhaven_template = interpretation.revisions()[3]
                == oteryn_gameplay_items::starter_grant::NEWHAVEN_STARTER_TEMPLATE_REVISION;
            let gameplay =
                crate::durability::character_progression::CurrentCharacterGameplayFence {
                    character_id,
                    game_session_id,
                    connection_generation: current.current_connection_generation(),
                    character_lease_generation: current.current_character_lease().generation(),
                    runtime_scope: current.current_runtime_scope(),
                    scope_ownership_generation: current.current_scope_generation(),
                    expected_character_revision: character_revision,
                };
            // A returning Character has all of this. One locked read says so, and the steps
            // it names are skipped; every other step still proves and writes for itself.
            phase.set("entry_state");
            let grants = EntryGrants {
                main_backpack: newhaven_template
                    || oteryn_gameplay_items::starter_grant::starting_loadout::items(
                        combat_build.build.vocation(),
                    )
                    .is_some(),
                newhaven_kit: newhaven_template && facts.vocation != crate::spell::Vocation::None,
            };
            entry_state = match budget
                .retry_durability("entry", async || {
                    self.root
                        .read_entry_state(
                            self.character,
                            self.holder,
                            gameplay,
                            native.source_digest(),
                            grants,
                        )
                        .await
                })
                .await
            {
                Ok(state) => state,
                Err(error) => return phase.unavailable(format_args!("{error:?}")),
            };
            #[cfg(test)]
            stage("equipment_initialize");
            phase.set("equipment");
            if !entry_state.equipment
                && let Err(error) = self
                    .root
                    .initialize_admission_equipment(
                        self.character,
                        self.holder,
                        &fence,
                        native.source_digest(),
                        request.operation(),
                    )
                    .await
            {
                #[cfg(test)]
                stage(&format!("equipment_refused:{error:?}"));
                use crate::durability::character_equipment::EquipmentError;
                return match error {
                    EquipmentError::Durability(error) => {
                        phase.unavailable(format_args!("{error:?}"))
                    }
                    EquipmentError::Database(error) => phase.unavailable(format_args!(
                        "{:?}",
                        crate::durability::DurabilityError::from(error)
                    )),
                    EquipmentError::Rejected(reason) => phase.unavailable(reason),
                };
            }
            if !entry_state.starter_items
                && let Err(outcome) = self
                    .initialize_starter_items(
                        native,
                        newhaven_template,
                        fence,
                        &combat_build.build,
                        facts.vocation,
                        phase,
                    )
                    .await
            {
                return (outcome, None, None);
            }
            #[cfg(test)]
            stage("familiar_initialize");
            phase.set("familiar_group");
            if !entry_state.familiar_group
                && let Err(error) = self
                    .root
                    .initialize_familiar_group(self.character, self.holder, gameplay)
                    .await
            {
                #[cfg(test)]
                stage(&format!("familiar_refused:{error:?}"));
                return phase.unavailable(format_args!("{error:?}"));
            }
        }
        let account = super::super::store::uuid_bytes(&request.binding().account_id);
        phase.set("wheel_vitals");
        let Ok(Ok(wheel_bonus)) = tokio::time::timeout_at(
            budget.deadline,
            self.read_admission_wheel_vital_bonuses(
                character_id,
                account,
                combat_build.build.vocation(),
                facts.level,
                true,
            ),
        )
        .await
        else {
            return (FirstEntryOutcome::RefusedUnavailable, None, None);
        };
        // Character facts, monk and stance loads are data reads, never current session authority.
        // Reject a changed root and resolve session, guard and assignment again after them.
        phase.set("revalidate_character");
        let latest_character = match self
            .root
            .observe_current_character(self.character, character_id)
            .await
        {
            Ok(character) => character,
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        };
        if latest_character.revision != character_revision {
            return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
        }
        phase.set("revalidate_session");
        let current = match store.observe_committed_admission(request.operation()).await {
            Ok(Some(current)) => current,
            Ok(None) => return (FirstEntryOutcome::RefusedStaleAuthority, None, None),
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        };
        if current.commit().character_id().as_bytes() != character_id.as_bytes() {
            return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
        }
        phase.set("authority_guard");
        let key = AdmissionAuthorityGuardKeyV1::Character(current.commit().character_id());
        let character = match AdmissionGuardStore::from_root(self.root.clone())
            .observe(key)
            .await
        {
            Ok(row) => row.map(|row| row.state),
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        };
        // CHAR-POSITION-0 §3.3: the durable position replaces `entry_start` as the input of the
        // owner step below, so it is read now, under this admission's session fence and before
        // the Channel-owner lock: party presence and the familiar's login placement, which run
        // after that step, then read the placed cell. A failed read leaves the actor unpositioned.
        let position_fence =
            crate::durability::character_progression::CurrentCharacterGameplayFence {
                character_id,
                game_session_id,
                connection_generation: current.current_connection_generation(),
                character_lease_generation: current.current_character_lease().generation(),
                runtime_scope: current.current_runtime_scope(),
                scope_ownership_generation: current.current_scope_generation(),
                expected_character_revision: character_revision,
            };
        phase.set("death_items");
        let pending_death = if entry_state.no_pending_death {
            None
        } else {
            match self.resume_pending_entry_death_items(position_fence).await {
                Ok(death) => death,
                Err(error) => return phase.unavailable(format_args!("{error:?}")),
            }
        };
        phase.set("home_town");
        if !entry_state.home_town
            && self
                .bundle_map()
                .and_then(|map| map.overlay.base().subareas.default_town)
                .is_some()
            && let Err(cause) = self.initialize_entry_home_town(game_session_id).await
        {
            return phase.unavailable(cause);
        }
        phase.set("tutorial_position");
        let Ok(mut read) = self.read_login_position(position_fence).await else {
            return phase.unavailable("tutorial_position_unavailable");
        };
        let left_house = read.house.take();
        let bought_teleport = read.temple_teleport.take();
        let Ok(decided) = self.tutorial_admission_position(position_fence, read).await else {
            return phase.unavailable("tutorial_position_unavailable");
        };
        // P20: check Crystal's hometown and special-tile rules before the owner places the actor.
        phase.set("premium_temple");
        let on_premium_tile = self.saved_premium_tile(&decided).await;
        let temple = match account {
            Some(account) => {
                match self
                    .premium_ended_entry_temple(account, game_session_id, on_premium_tile)
                    .await
                {
                    Ok(temple) => temple,
                    Err(cause) => return phase.unavailable(cause),
                }
            }
            None => None,
        };
        // A Store Temple Teleport moves its buyer at the next login. It leaves no fight, so
        // it waits for a login after the stored block.
        let store_teleport = match bought_teleport {
            Some(purchase)
                if temple.is_none()
                    && !fight_stored(saved_conditions.as_ref(), std::time::Instant::now()) =>
            {
                match self.store_teleport_temple(game_session_id, &decided).await {
                    Ok(temple) => temple.map(|(town, temple)| (purchase, town, temple)),
                    Err(cause) => return phase.unavailable(cause),
                }
            }
            _ => None,
        };
        let relocated = temple
            .or(store_teleport.map(|(_, _, temple)| temple))
            .map(|temple| decided.relocated(temple, self.world_id));
        let placement = relocated.as_ref().unwrap_or(&decided);
        let respawn_vitals = if let last_position::AdmissionPosition::Respawn(pending) = &decided {
            let Some(death) = pending_death.filter(|death| death.occurrence == pending.occurrence)
            else {
                return (FirstEntryOutcome::RefusedUnavailable, None, None);
            };
            super::death::black_skull_vitals(&death)
        } else {
            None
        };
        #[cfg(test)]
        stage("durable_position_read");
        phase.set("reserve_precondition");
        // A lost holder repeats this read, not the state loaded above.
        let assignment =
            budget
                .retry_durability("entry_assignment", async || {
                    match self.observed_assignment_precondition().await {
                    Err(crate::durability::runtime_scope_assignment::AssignmentError::Unavailable(
                        error,
                    )) => Err(error),
                    current => Ok(current),
                }
                })
                .await;
        match assignment {
            Ok(Ok(true)) => {}
            Ok(Ok(false)) => return (FirstEntryOutcome::RefusedStaleAuthority, None, None),
            Ok(Err(error)) => return phase.unavailable(format_args!("{error:?}")),
            Err(error) => return phase.unavailable(format_args!("{error:?}")),
        }
        phase.set("equipment_effects");
        // P18: a busy holder waits at the failing dependency within this budget
        // instead of replaying first entry.
        let Ok(equipment_effects) = self
            .read_admission_effects_within(game_session_id, Some((budget, position_fence)))
            .await
        else {
            return phase.unavailable("equipment_effects_unavailable");
        };
        // Finish detached reads under one captured lane predecessor. The final
        // session read proves the exact transport/lease before local publication.
        // Every monster cast moves the lane, so a changed predecessor repeats only these proofs:
        // the state loaded above stays exact while the Character revision does. On a populated
        // Channel a cast can fall into every round, so later rounds keep the lane for the time of
        // their two reads, each time for at most `LANE_PROOF_TURN`.
        let mut rounds = 0_u32;
        let permit = loop {
            phase.set("spell_lane");
            let permit = match budget
                .retry_durability("entry_spell_lane", async || self.spell_lane_permit().await)
                .await
            {
                Ok(permit) => permit,
                Err(error) => return phase.unavailable(format_args!("{error:?}")),
            };
            rounds = rounds.saturating_add(1);
            let lane = permit.read_fence();
            let held = (rounds > OPEN_LANE_PROOFS).then_some(permit);
            let proof_ends = held
                .as_ref()
                .map(|_| tokio::time::Instant::now() + LANE_PROOF_TURN);
            #[cfg(test)]
            let _ = FIRST_ENTRY_LANE.try_with(|probe| {
                if probe.interventions.borrow().len() < probe.casts
                    && self.spell_lane.try_acquire().is_some()
                {
                    probe.interventions.borrow_mut().push(probe.loads.get());
                }
            });
            let read = proof_within(budget, proof_ends, "entry_character", async || {
                match self
                    .root
                    .observe_current_character(self.character, character_id)
                    .await
                {
                    Err(
                        crate::durability::character_authority::CharacterAuthorityError::Unavailable(
                            error,
                        ),
                    ) => Err(error),
                    current => Ok(current),
                }
            });
            let latest = match read.await {
                None => {
                    // Others get the lane while this login waits for its turn.
                    drop(held);
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return phase.unavailable("spell_lane_proof_timeout");
                    }
                    continue;
                }
                Some(Ok(Ok(character))) => character,
                Some(Ok(Err(error))) => return phase.unavailable(format_args!("{error:?}")),
                Some(Err(error)) => return phase.unavailable(format_args!("{error:?}")),
            };
            if latest.revision != character_revision {
                return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
            }
            phase.set("final_session");
            let read = proof_within(budget, proof_ends, "entry_session", async || {
                store.observe_committed_admission(request.operation()).await
            });
            let fresh = match read.await {
                None => {
                    drop(held);
                    if !budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                    {
                        return phase.unavailable("spell_lane_proof_timeout");
                    }
                    continue;
                }
                Some(Ok(Some(fresh))) => fresh,
                Some(Ok(None)) => return phase.unavailable("committed_session_missing"),
                Some(Err(error)) => return phase.unavailable(format_args!("{error:?}")),
            };
            if item_fence_of(fresh) != item_fence_of(current)
                || fresh.current_transport() != current.current_transport()
            {
                return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
            }
            if let Some(permit) = held {
                break permit;
            }
            phase.set("resume_spell_lane");
            if let Some(permit) = self.spell_lane.try_resume_read(&lane) {
                break permit;
            }
            if tokio::time::Instant::now() >= budget.deadline {
                return phase.unavailable("spell_lane_predecessor_changed");
            }
        };
        // One Channel-owner lock covers the binding comparison and the write.
        phase.set("channel_owner");
        let mut runtime = self.runtime.lock().await;
        let expected = FirstEntryExpectation {
            game_session_id,
            transport,
            world_id: self.world_id,
            channel_id: self.channel_id,
            account_id: &request.binding().account_id,
            scope_generation: runtime.binding().scope_generation(),
        };
        if !first_entry_authority_is_current(&expected, current, character.as_ref()) {
            return (FirstEntryOutcome::RefusedStaleAuthority, None, None);
        }
        phase.set("restore_conditions");
        let Some(prepared_conditions) = super::super::condition_persistence::prepare(
            saved_conditions.as_ref(),
            current.current_character_lease().generation(),
            runtime.content_pin().server_artifact_digest(),
            self.owner_now().get(),
        ) else {
            return phase.unavailable("saved_conditions_rejected");
        };
        // A2 (D295 item 4): bind the admitted session's lease to its slot in this owner step,
        // from the read that just proved it current. No damage write is admitted before.
        if runtime
            .bind_attacker_lease(actor, game_session_id, current.current_character_lease())
            .is_err()
        {
            return phase.channel_refused("channel_bind_lease");
        }
        // CHAR-POSITION-0 §3.3: initialized and placed at the durable position in this one
        // owner step, before the lock is released and any owner reads the actor's position.
        #[cfg(test)]
        let _ = FAMILIAR_LOGIN_CHECKOUT.try_with(|probe| {
            probe.placement.set(probe.placement.get() + 1);
        });
        let (outcome, position) = match self
            .initialize_admitted_position_from(
                &mut runtime,
                actor,
                game_session_id,
                placement,
                left_house.as_ref(),
            )
            .await
        {
            Ok(FirstEntryPosition::Initialized(position)) => {
                (FirstEntryOutcome::Positioned, position)
            }
            Ok(FirstEntryPosition::Reconciled(position)) => {
                (FirstEntryOutcome::Reconciled, position)
            }
            Err(_) => return phase.channel_refused("channel_position"),
        };
        // Only an arrival uses the teleport: a retry finds its actor at the temple, but an
        // actor that never left the Channel stands where it was.
        let teleport_missed =
            store_teleport.is_some_and(|(_, _, temple)| !stands_at(temple, position.position()));
        #[cfg(test)]
        stage("position_initialized");
        // C2: the item fence of the admitted session, from the same current session read that
        // just proved it is this admission's own.
        let item_fence = item_fence_of(current);
        // Spell cast §4: the vitals and cooldowns are created in this same owner step, before the
        // actor's first command, and only from Character-owned facts; a monk's Serene is
        // evaluated here too (§8.2). CHAR-VITALS-1: a newly placed actor whose last-position row
        // saved its health and mana takes them, capped at its maxima, in this same step.
        let stored_vitals = respawn_vitals
            .map(|vitals| (vitals.health(), vitals.mana()))
            .or_else(|| {
                // A level gained before the logout and not installed there fills the
                // pools (Crystal player.cpp:3675-3677). The mark stays for the refresh.
                let level_gained = item_fence
                    .is_some_and(|fence| self.states.level_refresh.is_marked(fence.character_id));
                if level_gained {
                    return None;
                }
                last_position::admitted_vitals(placement, self.world_id)
            });
        // A retry finds its actor placed and keeps its pools, but a relocation that its first
        // attempt did not store still writes them.
        let saved_vitals = stored_vitals.filter(|_| outcome == FirstEntryOutcome::Positioned);
        let admitted_rest = (outcome == FirstEntryOutcome::Positioned)
            .then(|| bed_regen::admitted_rest(placement, self.world_id))
            .flatten();
        let gourmet_created = !self
            .states
            .spell_states
            .lock()
            .await
            .actors
            .iter()
            .any(|(present, session, _)| *present == actor && *session == game_session_id);
        if self
            .states
            .spell_states
            .lock()
            .await
            .initialize_admitted(
                &runtime,
                actor,
                game_session_id,
                facts,
                monk,
                self.owner_now(),
                saved_vitals,
                admitted_rest,
                wheel_bonus,
            )
            .is_none()
        {
            return phase.channel_refused("channel_spell_state");
        }
        if let Some(state) =
            self.states
                .spell_states
                .lock()
                .await
                .get_mut(&runtime, actor, game_session_id)
        {
            state.install_learned_spells(learned);
        }
        if gourmet_created {
            let mut states = self.states.spell_states.lock().await;
            let Some(state) = states.get_mut(&runtime, actor, game_session_id) else {
                return phase.channel_refused("channel_condition_owner");
            };
            if super::super::condition_persistence::restore(
                state,
                prepared_conditions,
                gourmet,
                self.owner_now().get(),
                admitted_rest,
            )
            .is_none()
            {
                return phase.channel_refused("channel_conditions");
            }
            super::super::item_use::gourmet::remember(
                &mut states,
                actor,
                game_session_id,
                gourmet,
                self.owner_now().get(),
            );
        }
        if self
            .install_admission_suppressions(&runtime, actor, game_session_id, equipment_effects)
            .await
            .is_none()
        {
            return phase.channel_refused("channel_equipment");
        }
        if !self.states.spell_states.lock().await.load_owned_stance(
            &runtime,
            actor,
            game_session_id,
            &stance,
            self.spells,
        ) {
            return phase.channel_refused("channel_stance");
        }
        if self
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, game_session_id)
            .and_then(|state| combat_build.install(state))
            .is_none()
        {
            return phase.channel_refused("channel_combat_build");
        }
        if !self
            .restore_pve_logout_block(&runtime, actor, game_session_id, saved_conditions.as_ref())
            .await
        {
            return phase.channel_refused("channel_pve_logout_block");
        }
        self.states.spell_states.lock().await.load_stamina_at(
            &runtime,
            actor,
            game_session_id,
            stamina,
            self.owner_now().get(),
        );
        self.states
            .resting_areas
            .install(game_session_id, actor, daily_streak);
        // Crystal Tile::postAddNotification runs StepIn on placement. Use the
        // admitted cell, including a fallback or relocation, after equipment
        // suppression is installed. A reconciled live actor already entered it.
        if gourmet_created && let Some(map) = self.bundle_map() {
            use super::super::paced_movement::underwater_drown::underwater;
            let destination = position.position();
            let now = self.owner_now().get();
            let mut states = self.states.spell_states.lock().await;
            states.stage_special_movement_step(
                &runtime,
                map,
                actor,
                game_session_id,
                now,
                None,
                destination,
                None,
            );
            states.stage_underwater_step(
                &runtime,
                actor,
                game_session_id,
                now,
                false,
                underwater(map, destination),
            );
        }
        if let Some(state) =
            self.states
                .spell_states
                .lock()
                .await
                .get(&runtime, actor, game_session_id)
        {
            operator_event(&format!(
                "event=session_rest_restored entry={outcome:?} created={gourmet_created} stored_food_ms={:?} food_ms={}",
                admitted_rest.map(|rest| rest[1]),
                state.bed_rest_snapshot(self.owner_now().get())[1],
            ));
        }
        let relocation = if relocated.is_some() && !teleport_missed {
            let Ok(position) = runtime.read_actor_position(actor) else {
                return phase.channel_refused("channel_relocation");
            };
            let mut placed = self.placed_record(&runtime, position.position());
            placed.record.vitals = stored_vitals.and_then(|(health, mana)| {
                crate::durability::character_last_position::LastVitals::new(health, mana)
            });
            placed.record.rest = bed_regen::admitted_rest(placement, self.world_id);
            Some(placed)
        } else {
            None
        };
        drop(runtime);
        phase.set("premium_relocation");
        if let Some(placed) = relocation {
            let saved = if let Some((purchase, town, _)) = store_teleport {
                self.commit_store_teleport(game_session_id, actor, placed, town, purchase)
                    .await
            } else {
                self.commit_premium_ended_relocation(
                    game_session_id,
                    actor,
                    &decided,
                    placed,
                    on_premium_tile,
                )
                .await
            };
            if let Err(cause) = saved {
                return phase.unavailable(cause);
            }
        }
        let decided = relocated.filter(|_| !teleport_missed).unwrap_or(decided);
        drop(permit);
        #[cfg(test)]
        stage("runtime_facts_initialized");
        phase.set("party_presence");
        if self
            .active_generation
            .and_then(|active| active.native_gameplay())
            .is_some()
        {
            let _ = self
                .refresh_source_party_presence(actor, game_session_id)
                .await;
        }
        // ARCH-PROGRESSION-SOURCE-0 §1.5: the committed, positioned session now has its
        // gameplay fence. Familiar Login reads the durable progression this step owns.
        phase.set("progression");
        if let Err(refusal) = budget
            .retry_unavailable(async || self.bind_positioned_progression(game_session_id).await)
            .await
        {
            return (
                phase.refuse(format_args!("{refusal:?}")),
                item_fence,
                Some(decided),
            );
        }
        // A Character without a vocation has no familiar; its absent build row is valid.
        if facts.vocation != crate::spell::Vocation::None
            && let Some(native) = self
                .active_generation
                .and_then(|active| active.native_gameplay())
            && let Some(config) = native.familiar_config()
        {
            phase.set("familiar_login");
            // The test seeds its durable Familiar checkpoint with the positioned fence.
            #[cfg(test)]
            if let Ok(Some(barrier)) = FAMILIAR_LOGIN_CHECKOUT.try_with(|probe| {
                (!probe.seed_started.replace(true)).then(|| probe.seed_barrier.clone())
            }) {
                barrier.0.notify_one();
                barrier.1.notified().await;
            }
            let login_budget =
                AdmissionRetryBudget::for_foreground_root(&game_session_id, self.root)
                    .unwrap_or_else(|_| {
                        AdmissionRetryBudget::for_root(&game_session_id, self.root)
                    });
            let access = self
                .refresh_and_apply_spell_access_with_budget(
                    actor,
                    game_session_id,
                    Some(&login_budget),
                )
                .await;
            // #2199: a familiar Login that did not complete restored neither the stored familiar
            // nor its cooldowns, so the entry fails closed like the other post-position owners.
            let (login, login_attempts) = Box::pin(familiar_login::run(
                async || {
                    Box::pin(self.initialize_familiar_login(
                        &login_budget,
                        actor,
                        game_session_id,
                        request,
                        native,
                        &access,
                        config,
                    ))
                    .await
                    .map(|_| ())
                },
                |error| error.retryable(),
                async || {
                    login_budget
                        .retries_unavailable(AdmissionRefusal::Unavailable)
                        .await
                        && tokio::time::Instant::now() < login_budget.deadline
                },
                |error, attempt| error.report(attempt),
            ))
            .await;
            phase.set_familiar_login_attempts(login_attempts);
            if let Err(error) = login {
                // Retain the placement marker so the outer first-entry retry cannot
                // replay placement and post-entry writes stay gated on unavailable storage.
                if error.unavailable() {
                    return (phase.refuse(format_args!("{error:?}")), None, Some(decided));
                }
                return (familiar_login_first_entry(outcome, false), None, None);
            }
        }
        if self.wheel_ruleset.is_some() {
            // Fresh actors start with the persisted remainder. A failed read
            // leaves the perk closed and the normal vitals owner can retry it.
            let _ = budget
                .retry_until(async || self.load_wheel_gift(actor, game_session_id).await)
                .await;
        }
        (outcome, item_fence, Some(decided))
    }
}

mod familiar_login;
mod retry;
mod starter;

#[cfg(test)]
use retry::EntryResult;
use retry::{EntryPhase, enter_with_retry};

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod store_teleport_tests {
    use super::{fight_stored, stands_at};
    use crate::durability::character_condition_snapshot::CharacterConditionSnapshot;
    use crate::foundation::MovementLocalPosition;
    use std::time::{Duration, Instant};

    #[test]
    fn a_stored_fight_keeps_the_teleport_until_its_deadline() {
        let now = Instant::now();
        let saved = |pve_logout_deadline| CharacterConditionSnapshot {
            lease_generation: 1,
            content_digest: [1; 32],
            conditions: serde_json::json!({"schema": 1, "conditions": []}),
            pve_logout_deadline,
            spell_cooldowns: Vec::new(),
        };
        let deadline = now + Duration::from_secs(1);
        assert!(!fight_stored(None, now));
        assert!(!fight_stored(Some(&saved(None)), now));
        assert!(fight_stored(Some(&saved(Some(deadline))), now));
        assert!(!fight_stored(Some(&saved(Some(deadline))), deadline));
    }

    #[test]
    fn only_a_cell_that_the_temple_placement_selects_is_an_arrival() {
        let cell = |x, floor| MovementLocalPosition { x, y: 11, floor };
        assert!(stands_at(cell(14, 7), cell(14, 7)));
        assert!(stands_at(cell(14, 7), cell(15, 7)));
        assert!(!stands_at(cell(14, 7), cell(14, 6)));
        assert!(!stands_at(cell(14, 7), cell(40, 7)));
    }
}
