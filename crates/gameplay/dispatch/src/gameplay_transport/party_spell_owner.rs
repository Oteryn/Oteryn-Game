//! The source spell party view joins a same-transaction strong World read with current
//! colocated physical actors/player states. It never authorizes membership from Slot cache.
use crate::durability::world_party;
use crate::durability::world_party::CurrentPartyPresence;
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::spell::harmony::SereneWorld;

pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::party_spell_owner::cast_party_world;
pub use oteryn_gameplay_dispatch_combat::gameplay_transport::party_spell_owner::read_source_party_world_in_transaction;
use oteryn_gameplay_dispatch_combat::gameplay_transport::party_spell_owner::{
    SereneFacts, SerenePlayer, SereneReads, compose_source_party_world, facts, virtue_party_bonuses,
};
pub use oteryn_gameplay_dispatch_core::gameplay_transport::party_spell_owner::SourcePartyWorld;

impl super::chat_intent::host::ComposedFreshAdmission<'_, '_, '_> {
    /// Actual admission/current owner producer, committed before the projection is cached.
    pub async fn refresh_source_party_presence(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        // Lock order (§1.2): the lane before any Channel guard.
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let presence = {
            let (runtime, states, _) = self.lock_spell_cast_owners(false).await;
            if runtime.assert_actor_spell_unreserved(actor).is_err()
                || states.has_pending_spell_commit(actor, session)
            {
                return false;
            }
            let Some(presence) = CurrentPartyPresence::qualify(&runtime, actor, session) else {
                return false;
            };
            presence
        };
        let Ok(view) = self
            .root
            .refresh_sampled_world_party_presence(&permit, self.character, self.holder, &presence)
            .await
        else {
            return false;
        };
        let (mut runtime, states, _) = self.lock_spell_cast_owners(false).await;
        presence.matches_current(&runtime)
            && !states.has_pending_spell_commit(actor, session)
            && runtime.project_world_party(actor, session, view).is_ok()
    }
    /// Idempotent source World deadline pass; no player command or invented caster identity.
    pub async fn drain_source_party_expiry(&self) -> Option<usize> {
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.optional_spell_lane_permit().await?;
        // The pass proves this scope generation itself; the runtime is not held over it.
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            runtime.binding()
        };
        self.root
            .drain_world_party_expiry(
                &permit,
                self.character,
                self.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .ok()
    }

    /// Source absence hides presence, never removes an actor or infers a clear combat lock.
    pub async fn drain_source_party_offline_presence(&self) -> Option<usize> {
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.optional_spell_lane_permit().await?;
        // The pass proves this scope generation itself; the runtime is not held over it.
        let binding = {
            let runtime = self.runtime.lock().await;
            runtime.owner_fence().ok()?;
            runtime.binding()
        };
        self.root
            .drain_world_party_offline_presence(
                &permit,
                self.character,
                self.holder,
                binding.runtime_scope(),
                binding.scope_generation().get(),
            )
            .await
            .ok()
    }
    /// Evaluate real World party membership on the actual owner cycle. Unknown SQL or
    /// member presence skips evaluation; it never substitutes a solo-party decision.
    ///
    /// Only a monk gives or needs anything here. A player whose current party projection
    /// (`refresh_source_party_presence`, the step before this one) has no party, or who is in a
    /// Channel without a monk, is evaluated without the database. The other turns read
    /// membership and Guiding Presence with no Channel guard held, and then prove the actor again.
    pub async fn refresh_source_party_serene(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Option<(u64, oteryn_protocol_oteryn::actor_spell::ActorVitals)> {
        // Lock order (§1.2): the lane before any Channel guard.
        let permit = self.optional_spell_lane_permit().await?;
        // Legacy baseline has its own explicitly scoped solo behavior. This is the native source path.
        self.active_generation?.native_gameplay()?;
        let reads = {
            let (runtime, mut states, _) = self.lock_spell_cast_owners(false).await;
            runtime.assert_actor_spell_unreserved(actor).ok()?;
            if states.has_pending_spell_commit(actor, session) {
                return None;
            }
            states.get(&runtime, actor, session)?;
            let census = runtime.positioned_player_census().ok()?;
            let party = runtime.cached_world_party(actor, session).ok()?;
            let needless = party.is_some_and(|party| {
                party.party_id.is_none()
                    || !census.iter().any(|(player, _, player_session)| {
                        states
                            .get(&runtime, *player, *player_session)
                            .is_some_and(|state| state.monk.is_some())
                    })
            });
            let now = self.owner_now();
            if needless {
                let state = states.get_mut(&runtime, actor, session)?;
                let changed = state.tick(now).ok()?;
                let bonus_changed = state
                    .install_virtue_party_bonuses(Default::default(), now.get())
                    .ok()?;
                return (changed || bonus_changed).then(|| (state.revision(), state.vitals()));
            }
            SereneReads {
                presence: CurrentPartyPresence::qualify(&runtime, actor, session)?,
                players: census
                    .into_iter()
                    .filter_map(|(player, _, player_session)| {
                        Some(SerenePlayer {
                            actor: player,
                            presence: CurrentPartyPresence::qualify(
                                &runtime,
                                player,
                                player_session,
                            )?,
                            character: runtime
                                .bound_attacker_lease(player, player_session)
                                .ok()
                                .map(|lease| *lease.character_id().as_bytes()),
                            guiding_possible: states
                                .get(&runtime, player, player_session)
                                .is_some_and(|state| {
                                    state.monk.is_some() && state.hunting_premium_current(now.get())
                                }),
                        })
                    })
                    .collect(),
            }
        };
        let facts = self.read_serene_party_facts(&permit, &reads).await?;
        let (runtime, mut states, _) = self.lock_spell_cast_owners(false).await;
        if !reads.presence.matches_current(&runtime)
            || runtime.assert_actor_spell_unreserved(actor).is_err()
            || states.has_pending_spell_commit(actor, session)
        {
            return None;
        }
        let world = compose_source_party_world(
            facts.source,
            &facts.characters,
            &runtime,
            &states,
            actor,
            session,
        )
        .ok()?;
        let now = self.owner_now();
        let bonuses = virtue_party_bonuses(&world, &facts.guiding, actor, now)?;
        let state = states.get_mut(&runtime, actor, session)?;
        let changed = state.tick_with_world(now, &world).ok()?;
        let bonus_changed = state
            .install_virtue_party_bonuses(bonuses, now.get())
            .ok()?;
        (changed || bonus_changed).then(|| (state.revision(), state.vitals()))
    }

    /// The World membership of the sampled actor, the Characters of the present players and the
    /// monks with Guiding Presence, from one read-only transaction. It holds the lane only.
    async fn read_serene_party_facts(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        reads: &SereneReads,
    ) -> Option<SereneFacts> {
        use crate::durability::{DurabilityError, spell_item_transaction as item_tx};
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                super::chat_intent::host::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                super::chat_intent::host::report_checkout_failure(&error);
                None
            }
        })?;
        let mut context = (self, reads);
        pass.run_with_context(&mut context, move |holder, deadline, ctx| {
            Box::pin(async move {
                let (owner, reads) = ctx;
                let binding = reads.presence.binding();
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let authority = item_tx::assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let source = world_party::read_world_party_for_presence_in_transaction(
                    &mut tx,
                    owner.root,
                    &authority,
                    &reads.presence,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let ruleset = crate::wheel_gem_data::WheelGemData::embedded()
                    .map_err(|_| DurabilityError::Unavailable)?
                    .wheel_ruleset()
                    .map_err(|_| DurabilityError::Unavailable)?;
                let mut characters = Vec::new();
                let mut guiding = Vec::new();
                for player in &reads.players {
                    let character = match player.character {
                        Some(character) => character,
                        None => {
                            let found = player
                                .presence
                                .current_character_in_transaction(&mut tx, owner.root, &authority)
                                .await?;
                            let Some(character) = found else { continue };
                            character
                        }
                    };
                    characters.push((player.actor, character));
                    if !player.guiding_possible
                        || !source.members.iter().any(|m| m.character == character)
                    {
                        continue;
                    }
                    let character = crate::domain::CharacterId::from_bytes(character)
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    if crate::durability::character_wheel::read_party_guiding_presence_in_transaction(
                        &mut tx, character, &ruleset,
                    )
                    .await?
                    {
                        guiding.push(player.actor);
                    }
                }
                tx.rollback().await?;
                Ok(SereneFacts {
                    source,
                    characters,
                    guiding,
                })
            })
        })
        .await
        .ok()
    }
}
