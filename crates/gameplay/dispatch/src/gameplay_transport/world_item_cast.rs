//! Source-backed world Item casts in the existing Channel and durable Item owners.
//! The original normalized grant survives an uncertain COMMIT. Neither a planner
//! result nor a historical receipt can supply current player or Content authority.
use super::native_combat_cast::{
    CastCaller, NativeCastDispatch, UnresolvedSpellCommit, is_cast_contention, still_owns_cast,
};
use super::{
    ChannelSpellStates, SpellCastIntent, SpellCastOutcome, check_committed_owner_batch,
    install_owner_batch,
};
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::character_build::BuildCommitOutcome;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_items_abi::*;
use crate::durability::spell_owner_commit::{SpellLanePermit, SpellWriterPass};
use crate::durability::{DurabilityError, spell_item_transaction as items};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::spell::cast::OwnerCastRefusal;
use crate::spell::{Execution, SpellDefinition};
use oteryn_protocol_oteryn::actor_spell::SpellCastDisposition;
use sha2::Digest;
use tokio::sync::MutexGuard;

#[path = "world_item_cast/from_memory.rs"]
mod from_memory;
use grant_reads::GrantReads;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::grant_reads;

pub use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::world_item_cast::PreparedWorldItemCast;
use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::{
    CommittedConjureCooldown, WORLD_ITEM_NEW_GRANT_REFUSED, current_facts_match, nonce,
    prepare_item_grant,
};
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::{restore_parked_world_items};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::world_item_cast::{grants_items};

impl super::super::ComposedFreshAdmission<'_, '_, '_> {
    /// Background recovery consumes only the privately retained original
    /// occurrence. It cannot allocate a new grant when no pending source exists.
    /// The lane comes first, so an attempt parked in `unresolved` is resolved before the marker
    /// is read.
    pub(in crate::gameplay_transport) async fn reconcile_pending_world_items<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        access: &A,
    ) -> NativeCastDispatch {
        let Some(mut permit) = self.optional_spell_lane_permit().await else {
            return NativeCastDispatch::Pending;
        };
        let original = {
            let states = self.states.spell_states.lock().await;
            states
                .pending_world_items
                .iter()
                .find(|p| p.is_for(actor, session))
                .map(|p| (p.intent, p.command.command_id().get()))
        };
        let Some((intent, command)) = original else {
            return NativeCastDispatch::NotApplicable;
        };
        self.cast_world_items_inner(
            actor,
            session,
            command,
            &intent,
            access,
            true,
            Some(&mut permit),
        )
        .await
    }
    /// Only this Item lane returns NotApplicable. A missing wire Item-instance
    /// handle remains unavailable; it is never supplied by target position.
    pub(in crate::gameplay_transport) async fn cast_world_items<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
    ) -> NativeCastDispatch {
        self.cast_world_items_inner(actor, session, command_id, intent, access, false, None)
            .await
    }
    /// The resolver of a world-item attempt parked in `unresolved` (ARCH-SPELL-LOCK-2 §1.6). It
    /// resumes the writer's retained retry path with the original attempt: the AlreadyCommitted
    /// branch when committed, the `Applied` branch in a new commit window when not. An attempt
    /// the pass does not install or release goes back into `unresolved`. The caller moved the
    /// attempt into the caster's marker.
    pub(in crate::gameplay_transport) async fn resolve_parked_world_items(
        &self,
        permit: &mut SpellLanePermit,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> &'static str {
        let original = super::PendingSpellMarker::take_original(
            &mut self.states.spell_states.lock().await.pending_world_items,
            actor,
            session,
        );
        let Some((command, intent)) = original else {
            return "consumed";
        };
        let access = self.refresh_spell_access(actor, session).await;
        let dispatch = self
            .cast_world_items_inner(
                actor,
                session,
                command,
                &intent,
                &access,
                true,
                Some(permit),
            )
            .await;
        let leftover = {
            let mut states = self.states.spell_states.lock().await;
            super::PendingSpellMarker::take_attempt(&mut states.pending_world_items, actor, session)
        };
        if let Some(attempt) = leftover {
            permit
                .open_commit_window(attempt, UnresolvedSpellCommit::park_world_item)
                .park();
        }
        super::native_combat_cast::dispatch_outcome_token(&dispatch)
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "the lane is the caller's when it resolves a parked attempt"
    )]
    async fn cast_world_items_inner<
        A: super::super::spell_access_facts::CurrentSpellAccessOwner + Sync,
    >(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        command_id: u64,
        intent: &SpellCastIntent,
        access: &A,
        reconcile_only: bool,
        lane: Option<&mut SpellLanePermit>,
    ) -> NativeCastDispatch {
        use super::super::spell_access_facts::{
            qualify_owned_cast_read, read_owned_cast_facts_in_transaction,
        };
        use crate::foundation::CommandId;
        let Some((spell, active_spell)) = self.spells.source_indexed(intent.spell) else {
            return NativeCastDispatch::NotApplicable;
        };
        let key = match &spell.execution {
            Execution::Conjure { .. } => "conjure",
            Execution::NativeProfile(profile) => {
                profile.spell()["execution"]["native_behavior"]["key"]
                    .as_str()
                    .unwrap_or("")
            }
            _ => return NativeCastDispatch::NotApplicable,
        };
        if !matches!(key, "random_item_grant" | "conjure" | "tile_item_operation") {
            return NativeCastDispatch::NotApplicable;
        }
        let rejected = || NativeCastDispatch::Outcome(SpellCastOutcome::rejected());
        if !active_spell || command_id == 0 {
            return rejected();
        }
        // Rune V1 supplies no exact ItemInstance/generation/slot handle. Refuse
        // rather than inventing a charge donor, corpse or Chameleon target.
        if !matches!(key, "random_item_grant" | "conjure") {
            return NativeCastDispatch::Outcome(SpellCastOutcome {
                refusal_detail: None,
                disposition: SpellCastDisposition::NotAvailable,
                vitals: None,
            });
        }
        let Some(active) = self.active_generation else {
            return rejected();
        };
        let Some(content) = active.native_gameplay() else {
            return rejected();
        };
        if self.rooms().gate_world_item_cast().is_none() {
            return rejected();
        }
        let caller = if reconcile_only {
            CastCaller::Reconcile
        } else {
            CastCaller::Foreground
        };
        let Ok(command) = CommandId::new(command_id).map(|id| CommandRef::new(session, id)) else {
            return rejected();
        };
        // Like a native cast, a fresh cast waits for its holder turn before it takes the lane.
        let waits = caller == CastCaller::Foreground && lane.is_none();
        let fence = match self.read_cast_fence_in_turn(session, waits).await {
            Ok(Some(fence)) => fence,
            Ok(None) => return rejected(),
            Err(error) => {
                return self
                    .settle_unreached_cast(caller, "item_fence", &error, actor, command, content)
                    .await;
            }
        };
        let character = fence.character_id;
        // Lock order (§1.2): the lane before any Channel guard.
        let mut acquired;
        let permit = match lane {
            Some(permit) => permit,
            None => {
                acquired = match self.cast_spell_lane_permit().await {
                    Ok(permit) => permit,
                    Err(error) => {
                        return self
                            .settle_unreached_cast(
                                caller,
                                "item_lane",
                                &error.into(),
                                actor,
                                command,
                                content,
                            )
                            .await;
                    }
                };
                &mut acquired
            }
        };
        let mut runtime = self.runtime.lock().await;
        let mut states = self.states.spell_states.lock().await;
        if runtime.player_control_facts(actor, session).is_err()
            || runtime.owner_fence().is_err()
            || runtime.content_pin().server_artifact_digest() != content.source_digest()
        {
            return rejected();
        }
        let Ok(attacker) = crate::foundation::CharacterId::decode(character.as_bytes()) else {
            return rejected();
        };
        match super::native_combat_cast::replay(
            &mut runtime,
            &mut states,
            actor,
            attacker,
            fence.character_lease_generation,
            command,
            intent,
        ) {
            Ok(Some(_)) => {
                return NativeCastDispatch::Outcome(SpellCastOutcome {
                    refusal_detail: None,
                    disposition: SpellCastDisposition::Cast,
                    vitals: super::observe_vitals(&runtime, &states, actor, session),
                });
            }
            Ok(None) => {}
            Err(_) => return rejected(),
        }
        // The marker (§1.4) stays for the whole pass; the pass holds the attempt itself.
        let retained = match states
            .pending_world_items
            .iter_mut()
            .find(|p| p.is_for(actor, session))
        {
            Some(marker) => {
                if marker.intent != *intent || marker.command != command {
                    return caller.keep_pending("item_marker", "other_original");
                }
                match marker.attempt.take() {
                    Some(attempt) => Some(attempt),
                    // The lane is held and holds nothing, so no pass or parked record owns it.
                    None => return caller.keep_pending("item_marker", "original_absent"),
                }
            }
            None => {
                if reconcile_only {
                    return NativeCastDispatch::NotApplicable;
                }
                if states.pending_world_items.try_reserve(1).is_err() {
                    return rejected();
                }
                states.pending_world_items.push(super::PendingSpellMarker {
                    actor,
                    session,
                    command,
                    intent: *intent,
                    attempt: None,
                });
                None
            }
        };
        let intent = *intent;
        // A cancelled pass parks what it holds, so the marker is always settled (§1.6).
        let writer = SpellWriterPass::new(
            permit,
            retained,
            super::native_combat_cast::UnresolvedSpellCommit::park_world_item,
            super::native_combat_cast::UnresolvedSpellCommit::park_vacant(
                super::native_combat_cast::ParkedMarkerKind::WorldItem,
                actor,
                session,
            ),
        );
        #[cfg(test)]
        let _ =
            super::native_combat_cast::CAST_OWNER_LOCK_WAIT.try_with(|notify| notify.notify_one());
        let objects = self.door.lock().await;
        let checkout = match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Ok(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                Err(true)
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                Err(is_cast_contention(&error.into()))
            }
        };
        let pass = match checkout {
            Ok(pass) => pass,
            Err(contended) => {
                drop(objects);
                let (leftover, parked) = writer.finish();
                let unstarted = leftover.is_none() && !parked;
                super::PendingSpellMarker::settle(
                    &mut states.pending_world_items,
                    actor,
                    session,
                    command,
                    intent,
                    leftover,
                    parked,
                );
                if caller == CastCaller::Foreground
                    && contended
                    && unstarted
                    && still_owns_cast(&runtime, &states, actor, session, attacker, &fence)
                {
                    return rejected();
                }
                return caller.keep_pending("item_checkout", "original_unsettled");
            }
        };
        // The descriptor is outside the bounded callback before any committing
        // await. Deadline cancellation cannot discard the original occurrence:
        // before the commit window it stays in the context, after it the window
        // parks it in the lane.
        // §1.5: the caster's rows are read without the Channel guards; the guarded span takes them
        // again and proves the owner.
        drop(objects);
        drop(states);
        drop(runtime);
        let guards: Option<(
            MutexGuard<'_, ChannelRuntimeV1>,
            MutexGuard<'_, ChannelSpellStates>,
            MutexGuard<'_, crate::world_runtime::LocalObjectRuntime>,
        )> = None;
        let mut context = (self, access, writer, guards, None);
        let result=pass.run_with_context(&mut context,move|holder,deadline,ctx|Box::pin(async move{
            let (owner,access,writer,guards,cooldown)=ctx;
            let owner=*owner;
            let (permit,pending)=writer.parts();
            let active=owner.active_generation.ok_or(DurabilityError::Unavailable)?;
            let content=active.native_gameplay().ok_or(DurabilityError::Unavailable)?;
            let room=owner.rooms().gate_world_item_cast().ok_or(DurabilityError::Unavailable)?;
            let spell=owner.spells.indexed(intent.spell).ok_or(DurabilityError::Unavailable)?;
            let item_fence=CurrentCharacterItemFence{character_id:fence.character_id,game_session_id:session,
                connection_generation:fence.connection_generation,character_lease_generation:fence.character_lease_generation,
                runtime_scope:fence.runtime_scope,scope_ownership_generation:fence.scope_ownership_generation};
            let mut tx=items::begin_spell_owner_transaction(holder,deadline).await?;
            let authority=items::assert_spell_item_authority_in_transaction(&mut tx,permit,owner.root,owner.character,
                owner.holder,&item_fence,command,content.source_digest()).await.map_err(|_|DurabilityError::Unavailable)?;
            let read=read_owned_cast_facts_in_transaction(&mut tx,owner.root,owner.character,owner.holder,&item_fence,
                command,active).await.map_err(|_|DurabilityError::Unavailable)?;
            let has_attacked_creature=if spell.aggressive && spell.range_tiles.is_some_and(|range| range > 0) {
                owner.states.attack.lock().await.combat_state(actor,session,owner.owner_now()).target.is_some()
            } else { false };
            let skull_allows=super::super::pvp_live::skull_allows_spell(
                &mut tx,&authority,spell,has_attacked_creature).await;
            let mute_end=if pending.is_none() {
                owner.root.spell_staff_mute_end_in_transaction(&mut tx,&authority).await?
            } else { 0 };
            let original_fence=pending.as_ref().map_or(fence,|attempt|attempt.fence);
            let reconnect=crate::durability::admission_journal::spell_reconnect::prove_pending_spell_reconnect(
                &mut tx,&authority,&original_fence,&item_fence).await?;
            let (runtime,states,objects)=owner.lock_spell_cast_owners(true).await;
            let objects=objects.ok_or(DurabilityError::Unavailable)?;
            if !runtime.owner_fence().is_ok_and(|scope|scope.is_current_for_scope(
                item_fence.runtime_scope,item_fence.scope_ownership_generation))
                || runtime.player_control_facts(actor,session).is_err()
                || runtime.content_pin().server_artifact_digest()!=content.source_digest() {
                return Err(DurabilityError::Unavailable);
            }
            *guards=Some((runtime,states,objects));
            // S (§1.1): the guarded span, through the staged installation and the verdict.
            let verdict={
                let (runtime,states,objects)=match guards.as_mut(){
                    Some((runtime,states,objects))=>(&mut **runtime,&mut **states,&**objects),
                    None=>return Err(DurabilityError::Unavailable),
                };
                let state=states.get(runtime,actor,session).ok_or(DurabilityError::Unavailable)?;
                // The cast and its access snapshot share one preparation time. An access
                // read crossing expiry cannot admit a command that was still cooling.
                let now=owner.owner_now();
                let owned=qualify_owned_cast_read(&read,command,&item_fence,runtime,actor,state,active,
                    *access,now.get()).map_err(|_|DurabilityError::Unavailable)?;
                // The caster may have died, been muted or been gated while its rows were read.
                let skull_allows=skull_allows && !(pending.is_none() && (states.is_dead(actor)
                    || super::fresh_cast_stopped(owner,runtime,states,(actor,session),&intent,mute_end,now)));
                if pending.is_none(){
                    if !skull_allows {
                        Box::pin(super::native_combat_cast::refusal_on_live_transaction(&mut tx)).await?;
                        return Ok(NativeCastDispatch::Outcome(SpellCastOutcome::rejected()));
                    }
                    let decision=oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(nonce(
                        b"oteryn:world-item-draw:v1",actor,session,command_id,&[]));
                    let stream=oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(content.source_digest());
                    let mut ordinal=0_u64;let mut invalid_draw=false;
                    let mut draw=|minimum,maximum|{
                        let sample=oteryn_simulation_determinism::deterministic_decision_u64(&stream,decision,
                            "spell.cast.draw",ordinal);
                        let next=ordinal.checked_add(1);
                        match (sample,next){
                            (Ok(sample),Some(next))=>{ordinal=next;crate::spell::uniform_draw(sample,minimum,maximum)},
                            _=>{invalid_draw=true;minimum},
                        }
                    };
                    let prepared=match prepare_item_grant(&mut GrantReads::Stored(&mut tx),&authority,runtime,states,room,objects,content,owned.clone(),
                        spell,intent,fence,command,now,&mut draw).await{
                        Ok(p)=>p,
                        Err(refusal)=>return Ok(NativeCastDispatch::Outcome(SpellCastOutcome {
                            refusal_detail: refusal.detail,
                            disposition: refusal.disposition,
                            vitals: None,
                        })),
                    };
                    if invalid_draw{return Err(DurabilityError::Unavailable);}
                    *pending=Some(prepared);
                }
                let attempt=pending.as_mut().ok_or(DurabilityError::Unavailable)?;
                if states.get(runtime,actor,session)!=Some(&attempt.before)
                    || runtime.read_actor_position(actor).map_err(|_|DurabilityError::Unavailable)?!=attempt.position
                    || !current_facts_match(attempt,&owned,reconnect.as_ref())
                    || attempt.fence.character_lease_generation!=fence.character_lease_generation {
                    return Err(DurabilityError::Unavailable);
                }
                states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                    .hold_prepared_before_sql(runtime,&attempt.presentation,&attempt.batch)
                    .map_err(|_|DurabilityError::Unavailable)?;
                states.presentations.as_ref().ok_or(DurabilityError::Unavailable)?
                    .validate_prepared(runtime,&attempt.presentation,&attempt.batch)
                    .map_err(|_|DurabilityError::Unavailable)?;
                attempt.player.validate_current(runtime,states).map_err(|_|DurabilityError::Unavailable)?;
                runtime.reserve_spell_batch(&mut attempt.physical).map_err(|_|DurabilityError::Unavailable)?;
                if skull_allows {
                    owned.check_current_access(spell,owner.owner_now().get())
                        .map_err(|_|items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED))
                } else {
                    Err(items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED))
                }
            };
            // Release after S: the COMMIT and the post-commit transaction hold only the lane.
            *guards=None;
            if !skull_allows {
                // The skull read folds a failed statement into its refusal.
                Box::pin(super::native_combat_cast::refusal_on_live_transaction(&mut tx)).await?;
            }
            let attempt=pending.as_ref().ok_or(DurabilityError::Unavailable)?;
            let outcome=match items::apply_spell_items_in_transaction_guarded(&mut tx,&authority,&attempt.request,verdict,&crate::gameplay_transport::world_required_field_guard::player_origin(&owner.required_capabilities)).await{
                Ok(outcome)=>outcome,
                Err(items::SpellItemError::Rejected(WORLD_ITEM_NEW_GRANT_REFUSED
                    | "no equipped main backpack" | "backpack capacity exceeded")
                    | items::SpellItemError::FieldCapabilityRefused)=>{
                    // The writer holds the exact-command lock and found no historical receipt.
                    // Only a successful rollback proves this attempt cannot later COMMIT.
                    tx.rollback().await.map_err(|_|DurabilityError::Unavailable)?;
                    let mut runtime=owner.runtime.lock().await;
                    let mut states=owner.states.spell_states.lock().await;
                    if attempt.physical.will_apply(){
                        runtime.release_definitely_uncommitted_spell_batch(&attempt.physical)
                            .map_err(|_|DurabilityError::Unavailable)?;
                    }
                    states.presentations.as_mut().ok_or(DurabilityError::Unavailable)?
                        .release_definitely_uncommitted(&attempt.presentation);
                    *pending=None;
                    return Ok(NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:SpellCastDisposition::Rejected,
                        vitals:super::observe_vitals(&runtime,&states,actor,session)}));
                }
                Err(_)=>return Err(DurabilityError::Unavailable),
            };
            let historical=matches!(outcome,SpellItemTransactionOutcome::AlreadyCommitted(_));
            let attempt=pending.take().ok_or(DurabilityError::Unavailable)?;
            let mut window=permit.open_commit_window(attempt,UnresolvedSpellCommit::park_world_item);
            // A historical outcome is marked before any fallible follow-up, so each later
            // failure parks the attempt and keeps the lane fenced.
            if historical{window.mark_already_committed();}
            let training=async{
                let attempt=window.attempt();
                let formula=content.training_formula().ok_or(DurabilityError::Unavailable)?;
                Ok::<_,DurabilityError>(match attempt.training.request(){
                    Some(request)=>Some(crate::durability::character_build::prepare_character_build_in_transaction(
                        owner.root,&mut tx,owner.character,owner.holder,attempt.fence,request.clone(),formula)
                        .await.map_err(|_|DurabilityError::Unavailable)?),None=>None,
                })
            }.await;
            let training=match training{
                Ok(training)=>training,
                Err(error)=>{
                    if !historical && let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            let committed=match outcome{
                SpellItemTransactionOutcome::Applied(descriptor)=>{
                    match items::stage_spell_owner_commit(&mut tx,&authority,descriptor,None,None,deadline).await{
                        Ok(staged)=>crate::durability::spell_owner_commit::commit_spell_owner_transaction(tx,staged,&mut window).await,
                        Err(_)=>Err(DurabilityError::Unavailable),
                    }
                },
                SpellItemTransactionOutcome::AlreadyCommitted(descriptor)=>{
                    let proof=items::reconcile_spell_owner_commit_in_transaction(&mut tx,&authority,descriptor,None)
                        .await.map_err(|_|DurabilityError::Unavailable);drop(tx);proof
                },
            };
            let proof=match committed{
                Ok(proof)=>proof,
                Err(error)=>{
                    // Proven uncommitted: the attempt goes back to the marker. Otherwise the
                    // window parks it.
                    if let Ok(attempt)=window.reclaim_uncommitted(){*pending=Some(attempt);}
                    return Err(error);
                },
            };
            // From here every early return parks the attempt through the window's Drop.
            let training=training.map(|p|p.after_commit(&proof)).transpose().map_err(|_|DurabilityError::InvalidStoredState)?;
            let receipt=training.as_ref().map(|r|match r{BuildCommitOutcome::Committed(r)|BuildCommitOutcome::AlreadyCommitted(r)=>r});
            let mut runtime=owner.runtime.lock().await;
            let mut states=owner.states.spell_states.lock().await;
            // Phase 1: every fallible check borrows the attempt; nothing moves.
            let checked={
                let attempt=window.attempt();
                let anchor=attempt.batch.anchor.as_ref().ok_or(DurabilityError::InvalidStoredState)?;
                attempt.training.check_install(&attempt.before,&attempt.paid,anchor,receipt)
                    .map_err(|_|DurabilityError::InvalidStoredState)?;
                let preview=attempt.training.qualified_preview(&attempt.paid).map_err(|_|DurabilityError::InvalidStoredState)?;
                attempt.player.check_rebind_training(&runtime,&states,&preview).map_err(|_|DurabilityError::InvalidStoredState)?;
                let checked=check_committed_owner_batch(&runtime,&states,&attempt.physical,Some(&attempt.player))
                    .map_err(|_|DurabilityError::InvalidStoredState)?;
                if states.presentations.is_none(){return Err(DurabilityError::InvalidStoredState);}
                checked
            };
            // Keep the fight update in the same owner turn as the grant. Await the
            // attack owner while cancellation can still park the committed attempt.
            let mut attack=if spell.aggressive {
                let mut attack=owner.states.attack.lock().await;
                attack.prepare_shared_experience_record(&runtime,actor,session);
                Some(attack)
            } else { None };
            // Phase 2: no awaited work, allocation, new random draw or fallible branch.
            let mut attempt=window.install();
            attempt.training.install_into(&mut attempt.paid);
            attempt.player.install_rebind_training(attempt.paid);
            let receipt=install_owner_batch(&mut runtime,&mut states,attempt.physical,Some(attempt.player),checked);
            if receipt.applied {
                states.analyser.supplies(attempt.actor, attempt.session, &attempt.request.operations);
                // Let the live inventory projection reread the applied grant and any reagent debit.
                owner.states.tutorial_sessions.inventory_changed(attempt.session);
                if let (Some(attack),Some(at))=(&mut attack,attempt.batch.now_us) {
                    attack.record_aggressive_spell(&runtime,attempt.actor,attempt.session,at);
                }
            }
            if receipt.applied && let Some(presentations)=states.presentations.as_mut(){
                presentations.install_preflighted(
                    attempt.presentation,
                    &receipt,
                    oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                );
            }
            if receipt.applied && key=="conjure"
                && let (Some(started),Some(anchor))=(attempt.batch.now_us,attempt.batch.anchor){
                *cooldown=Some(CommittedConjureCooldown{
                    started,deadlines:anchor.cooldown_deadlines,trace:attempt.connection_trace,
                });
            }
            Ok(NativeCastDispatch::Outcome(SpellCastOutcome{refusal_detail: None,disposition:SpellCastDisposition::Cast,
                vitals:super::observe_vitals(&runtime,&states,actor,session)}))
        })).await;
        let (_, _, writer, guards, cooldown) = context;
        drop(guards);
        let mut states = self.states.spell_states.lock().await;
        let (leftover, parked) = writer.finish();
        super::PendingSpellMarker::settle(
            &mut states.pending_world_items,
            actor,
            session,
            command,
            intent,
            leftover,
            parked,
        );
        drop(states);
        if let Some(cooldown) = cooldown {
            cooldown.emit(self.emit, spell, intent, command_id);
        }
        match result {
            Ok(result) => result,
            Err(error) => caller.keep_pending(
                "item_pass",
                crate::gameplay_transport::durability_error_token(&error),
            ),
        }
    }
}
