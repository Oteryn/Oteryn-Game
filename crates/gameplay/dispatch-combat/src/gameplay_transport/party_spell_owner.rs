//! The source spell party view joins a same-transaction strong World read with current
//! colocated physical actors/player states. It never authorizes membership from Slot cache.

use crate::durability::admission_journal::party_target_binding;
use crate::durability::spell_item_transaction::{SpellItemAuthority, SpellItemError};
use crate::durability::world_party;
use crate::durability::world_party::CurrentPartyPresence;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot, PartyPresence,
    PartySnapshot,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::cast_reads::CastReads;
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::{ChainCreature, TilePosition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::party_spell_owner::SourcePartyWorld;
use oteryn_gameplay_spell_rules::native_actor_states::PartyMemberFacts;
use sqlx::{Postgres, Transaction};

pub fn creature(actor: ExactActorRef, position: MovementPositionSnapshot) -> ChainCreature {
    let p = position.position();
    ChainCreature {
        id: u64::from(actor.actor_local_id()),
        actor: crate::spell::combat_execution::actor_atom(actor),
        position: TilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
    }
}

pub fn facts(
    actor: ExactActorRef,
    state: &PlayerSpellState,
    position: MovementPositionSnapshot,
    party: Option<u64>,
) -> PartyMemberFacts {
    let p = position.position();
    let vitals = state.vitals();
    PartyMemberFacts {
        id: u64::from(actor.actor_local_id()),
        party_id: party,
        vocation: state.source_party_vocation(),
        x: p.x,
        y: p.y,
        floor: p.floor,
        alive: vitals.health > 0,
        removed: false,
        health: u64::from(vitals.health),
        max_health: u64::from(state.character_facts().max_health),
    }
}

/// Call with actual runtime -> player locks and source transaction held throughout use.
/// Foreign-Channel members remain authoritative World membership but have no local spell tile.
pub async fn read_source_party_world_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    session: GameSessionId,
) -> Result<SourcePartyWorld, SpellItemError> {
    if !runtime
        .player_control_facts(caster, session)
        .is_ok_and(|f| f.control_loss.is_none())
        || authority.game_session_id() != session
    {
        return Err(SpellItemError::Rejected("party caster owner"));
    }
    let source = world_party::read_world_party_in_transaction(tx, authority).await?;
    let mut characters = Vec::new();
    for (actor, member_session) in possible_members(&source, runtime, caster)? {
        let character = party_target_binding::current_colocated_party_character_in_transaction(
            tx,
            root,
            authority,
            runtime,
            actor,
            member_session,
        )
        .await?
        .ok_or(SpellItemError::Rejected(
            "party member current journal unavailable",
        ))?;
        characters.push((actor, character));
    }
    compose_source_party_world(source, &characters, runtime, states, caster, session)
}

/// [`read_source_party_world_in_transaction`] for a cast that may read the copies of the
/// Channel instead. They name the members the runtime binds to a Character; a member they do
/// not know refuses the view, and the cast then reads the stored rows.
pub async fn cast_party_world(
    reads: &mut CastReads<'_, '_>,
    root: &crate::durability::DurabilityRoot,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    session: GameSessionId,
) -> Result<SourcePartyWorld, SpellItemError> {
    let Some(facts) = reads.facts() else {
        let tx = reads
            .stored()
            .ok_or(SpellItemError::Rejected("party source"))?;
        return read_source_party_world_in_transaction(
            tx, root, authority, runtime, states, caster, session,
        )
        .await;
    };
    let world = kept_party_world(facts, authority, runtime, states, caster, session);
    if world.is_err() {
        // Noted: the stored rows decide.
        reads.stored();
    }
    world
}

pub fn kept_party_world(
    facts: &crate::durability::monster_turn_facts::MonsterTurnFacts,
    authority: &SpellItemAuthority,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    session: GameSessionId,
) -> Result<SourcePartyWorld, SpellItemError> {
    let present = |actor, of| {
        runtime
            .player_control_facts(actor, of)
            .is_ok_and(|f| f.control_loss.is_none())
    };
    if !present(caster, session) || authority.game_session_id() != session {
        return Err(SpellItemError::Rejected("party caster owner"));
    }
    let source = facts
        .party_views(runtime, &[(caster, session)])
        .and_then(|views| views.into_iter().next())
        .map(|(_, view)| view)
        .filter(|view| !facts.party_is_old(runtime, view))
        .ok_or(SpellItemError::Rejected("party is not in memory"))?;
    let mut characters = Vec::new();
    for (actor, member_session) in possible_members(&source, runtime, caster)? {
        let lease = runtime
            .bound_attacker_lease(actor, member_session)
            .ok()
            .filter(|_| present(actor, member_session))
            .ok_or(SpellItemError::Rejected("party member is not in memory"))?;
        characters.push((actor, *lease.character_id().as_bytes()));
    }
    compose_source_party_world(source, &characters, runtime, states, caster, session)
}

/// The present players other than `caster` that can be members of its party. The runtime names
/// the Character of its player; only a member, or a player without a named Character, is kept.
pub fn possible_members(
    source: &PartySnapshot,
    runtime: &ChannelRuntimeV1,
    caster: ExactActorRef,
) -> Result<Vec<(ExactActorRef, GameSessionId)>, SpellItemError> {
    if source.party_id.is_none() {
        return Ok(Vec::new());
    }
    Ok(runtime
        .positioned_player_census()
        .map_err(|_| SpellItemError::Rejected("party current bounded census"))?
        .into_iter()
        .map(|(actor, _, session)| (actor, session))
        .filter(|(actor, session)| {
            *actor != caster
                && !runtime
                    .bound_attacker_lease(*actor, *session)
                    .is_ok_and(|lease| {
                        !source
                            .members
                            .iter()
                            .any(|m| m.character == *lease.character_id().as_bytes())
                    })
        })
        .collect())
}

/// Join the World membership `source` with the current physical actors. `resolved` names the
/// Character of every present possible member; one it does not name refuses the view.
#[allow(
    clippy::expect_used,
    reason = "post-validation commit invariant; a fallible exit here would leave a partial owner write"
)]
pub fn compose_source_party_world(
    source: PartySnapshot,
    resolved: &[(ExactActorRef, [u8; 16])],
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    caster: ExactActorRef,
    session: GameSessionId,
) -> Result<SourcePartyWorld, SpellItemError> {
    let possible = possible_members(&source, runtime, caster)?;
    let caster_state = states
        .get(runtime, caster, session)
        .ok_or(SpellItemError::Rejected("party caster vitals unavailable"))?;
    let caster_position = runtime
        .read_actor_position(caster)
        .map_err(|_| SpellItemError::Rejected("party caster position"))?;
    let mut physical = vec![(caster, session, caster_position, caster_state.clone())];
    let mut party = source.party_id.map(|_| Vec::new());
    // A local occurrence ordinal identifies equality inside this already-qualified group.
    // It is never a public PartyId nor an authorization token.
    let local_party = source.party_id.map(|_| 1);
    let caster_facts = facts(caster, caster_state, caster_position, local_party);
    let mut member_facts = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut source_order = std::collections::BTreeMap::new();
    if source.party_id.is_some() {
        for member in &source.members {
            if member.character == source.character {
                seen.insert(member.character);
                source_order.insert(caster_facts.id, member.invitation_order);
                member_facts.push(caster_facts);
                party
                    .as_mut()
                    .expect("qualified party")
                    .push(creature(caster, caster_position));
            }
        }
    }
    // Every player, and only the creatures beside the caster: the rest of the World neither
    // joins a party nor counts below.
    let census = runtime
        .positioned_player_census()
        .map_err(|_| SpellItemError::Rejected("party current bounded census"))?;
    let beside = runtime
        .positioned_actors_near(caster_position.position(), 1)
        .map_err(|_| SpellItemError::Rejected("party current bounded census"))?;
    let census = census
        .into_iter()
        .map(|(actor, position, session)| (actor, position, Some(session)))
        .chain(beside.iter().copied().filter(|row| row.2.is_none()));
    let mut adjacent = 0_u32;
    for (actor, position, actor_session) in census {
        if actor == caster {
            continue;
        }
        if let Some(member_session) = actor_session {
            if !possible.contains(&(actor, member_session)) {
                continue;
            }
            let character = resolved
                .iter()
                .find(|(named, _)| *named == actor)
                .map(|(_, character)| *character)
                .ok_or(SpellItemError::Rejected(
                    "party member current journal unavailable",
                ))?;
            let Some(member) = source.members.iter().find(|m| m.character == character) else {
                continue;
            };
            if member.presence == PartyPresence::Offline
                || (member.presence == PartyPresence::Channel
                    && runtime
                        .binding()
                        .channel_id()
                        .is_none_or(|channel| member.channel != Some(*channel.as_bytes())))
            {
                return Err(SpellItemError::Rejected(
                    "party presence projection changed",
                ));
            }
            let state =
                states
                    .get(runtime, actor, member_session)
                    .ok_or(SpellItemError::Rejected(
                        "party member current vitals unavailable",
                    ))?;
            if state.vitals().health == 0 {
                seen.insert(character);
                continue;
            }
            seen.insert(character);
            source_order.insert(u64::from(actor.actor_local_id()), member.invitation_order);
            physical.push((actor, member_session, position, state.clone()));
            member_facts.push(facts(actor, state, position, local_party));
            party
                .as_mut()
                .expect("qualified party")
                .push(creature(actor, position));
        } else if source.party_id.is_some() {
            let p = position.position();
            let c = caster_position.position();
            if p.floor != c.floor || p.x.abs_diff(c.x) > 1 || p.y.abs_diff(c.y) > 1 {
                continue;
            }
            // Pinned Canary counts only monsters without a master. Official8944 supersedes
            // the old source threshold6 with8; the existing Serene owner applies8.
            let snapshot = runtime
                .companion_snapshot(actor)
                .map_err(|_| SpellItemError::Rejected("adjacent monster source policy unknown"))?;
            if snapshot.state.master.is_none() {
                adjacent = adjacent
                    .checked_add(1)
                    .ok_or(SpellItemError::Rejected("Serene count overflow"))?;
            }
        }
    }
    for member in &source.members {
        if runtime
            .binding()
            .channel_id()
            .is_some_and(|channel| member.channel == Some(*channel.as_bytes()))
            && !seen.contains(&member.character)
        {
            return Err(SpellItemError::Rejected(
                "colocated party actor unavailable",
            ));
        }
    }
    if source.party_id.is_some() && !seen.contains(&source.character) {
        return Err(SpellItemError::Rejected("caster absent from strong party"));
    }
    // Source selection ties keep invitation order, not slot order or arbitrary roster ordering.
    member_facts.sort_by_key(|f| source_order.get(&f.id).copied().unwrap_or(u64::MAX));
    Ok(SourcePartyWorld {
        source,
        caster: creature(caster, caster_position),
        party,
        physical,
        caster_facts,
        member_facts,
        adjacent_masterless_monsters: adjacent,
    })
}

/// What one Serene turn samples under the Channel guards before it reads the World.
pub struct SereneReads {
    pub presence: CurrentPartyPresence,
    pub players: Vec<SerenePlayer>,
}

pub struct SerenePlayer {
    pub actor: ExactActorRef,
    pub presence: CurrentPartyPresence,
    /// The Character that the runtime names for this player.
    pub character: Option<[u8; 16]>,
    pub guiding_possible: bool,
}

pub struct SereneFacts {
    pub source: PartySnapshot,
    pub characters: Vec<(ExactActorRef, [u8; 16])>,
    /// Members with the Guiding Presence conviction.
    pub guiding: Vec<ExactActorRef>,
}

/// The bonuses that the monks of `world` give to `actor` at `now`.
pub fn virtue_party_bonuses(
    world: &SourcePartyWorld,
    guiding_monks: &[ExactActorRef],
    actor: ExactActorRef,
    now: oteryn_simulation_determinism::SemanticTimeMicros,
) -> Option<crate::spell::harmony::VirtuePartyBonuses> {
    use oteryn_gameplay_spell_rules::native_actor_states::PartyBonusKind;
    use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
    use oteryn_gameplay_spell_rules::native_actor_states::plan_party_bonuses_with_guiding;
    let mut bonuses = crate::spell::harmony::VirtuePartyBonuses::default();
    let parameters = crate::spell::stance_execution::virtue_party_parameters()?;
    let mut mantra_holder = None;
    for (monk_actor, _, _, monk_state) in &world.physical {
        let Some(monk) = &monk_state.monk else {
            continue;
        };
        let Some(facts) = world
            .member_facts
            .iter()
            .find(|f| f.id == u64::from(monk_actor.actor_local_id()))
        else {
            continue;
        };
        if !facts.alive || facts.removed {
            continue;
        }
        let serene = if *monk_actor == actor {
            let mut monk = monk.clone();
            monk.tick(now, world).ok()?;
            monk.serene()
        } else {
            monk.serene()
        };
        let guiding = guiding_monks.contains(monk_actor);
        // PR #2771 ANSWER6544065111's unprojected decision is superseded by
        // the owner-approved mechanic C11 wave plan. Canary party.cpp:308-350
        // selects the strongest Guiding holder and shares integer-half Mantra
        // with every other party player; shared experience is not consulted.
        if guiding && mantra_holder.is_none_or(|(_, mantra)| monk_state.equipped_mantra() > mantra)
        {
            mantra_holder = Some((*monk_actor, monk_state.equipped_mantra()));
        }
        if !matches!(
            monk_state.standard_stance(),
            Some(StandardStance::Harmony | StandardStance::Justice | StandardStance::Sustain)
        ) {
            continue;
        }
        let plans = plan_party_bonuses_with_guiding(
            parameters,
            *facts,
            &world.member_facts,
            true,
            serene,
            guiding,
        )
        .ok()?;
        for plan in plans
            .into_iter()
            .filter(|p| p.target == u64::from(actor.actor_local_id()))
        {
            let percent = plan.percent.unsigned_abs();
            let bonus = match plan.kind {
                PartyBonusKind::DamageTaken => &mut bonuses.damage_reduction,
                PartyBonusKind::AutoAttackDamage => &mut bonuses.auto_attack,
                PartyBonusKind::SpellAndRuneDamage => &mut bonuses.spell_damage,
                PartyBonusKind::SpellAndRuneHealing => &mut bonuses.spell_healing,
            };
            *bonus = (*bonus).max(percent);
        }
    }
    if let Some((holder, mantra)) = mantra_holder
        && holder != actor
    {
        bonuses.mantra = mantra / 2;
    }
    Some(bonuses)
}

/// Whether `stored` is the party that `held` shows, read no earlier.
fn is_same_party(held: &PartySnapshot, stored: &PartySnapshot) -> bool {
    held.observed_database_micros <= stored.observed_database_micros
        && *held
            == PartySnapshot {
                observed_database_micros: held.observed_database_micros,
                ..stored.clone()
            }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// Actual admission/current owner producer, committed before the projection is cached.
    pub async fn refresh_source_party_presence(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if self.source_party_is_projected(actor, session).await {
            return true;
        }
        // Lock order (§1.2): the lane before any Channel guard.
        let Some(permit) = self.optional_spell_lane_permit().await else {
            return false;
        };
        let presence = {
            let (runtime, states, _) = self.host.lock_spell_cast_owners(false).await;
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
        let (mut runtime, states, _) = self.host.lock_spell_cast_owners(false).await;
        presence.matches_current(&runtime)
            && !states.has_pending_spell_commit(actor, session)
            && runtime.project_world_party(actor, session, view).is_ok()
    }

    /// Whether the stored party and presence are those that this player already has here. Almost
    /// every period ends with this, without the lane. Any difference goes through the lane,
    /// where no command can change the party between the read and the projection.
    async fn source_party_is_projected(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        if !self.root.has_read_connections() {
            return false;
        }
        let presence = {
            let (runtime, states, _) = self.host.lock_spell_cast_owners(false).await;
            if runtime.assert_actor_spell_unreserved(actor).is_err()
                || states.has_pending_spell_commit(actor, session)
                || !matches!(runtime.cached_world_party(actor, session), Ok(Some(_)))
            {
                return false;
            }
            let Some(presence) = CurrentPartyPresence::qualify(&runtime, actor, session) else {
                return false;
            };
            presence
        };
        let Some(stored) = self
            .root
            .observe_stored_party_presence(self.character, self.holder, &presence)
            .await
        else {
            return false;
        };
        let (mut runtime, states, _) = self.host.lock_spell_cast_owners(false).await;
        // The projection takes only the later time of this read.
        presence.matches_current(&runtime)
            && !states.has_pending_spell_commit(actor, session)
            && matches!(runtime.cached_world_party(actor, session), Ok(Some(held)) if is_same_party(held, &stored))
            && runtime.project_world_party(actor, session, stored).is_ok()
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
            let (runtime, mut states, _) = self.host.lock_spell_cast_owners(false).await;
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
            let now = self.host.owner_now();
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
        let (runtime, mut states, _) = self.host.lock_spell_cast_owners(false).await;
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
        let now = self.host.owner_now();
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
    pub async fn read_serene_party_facts(
        &self,
        permit: &crate::durability::spell_owner_commit::SpellLanePermit,
        reads: &SereneReads,
    ) -> Option<SereneFacts> {
        use crate::durability::DurabilityError;
        use crate::durability::spell_item_transaction as item_tx;
        let pass = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                oteryn_gameplay_dispatch_core::gameplay_transport::report_checkout_failure(&error);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foundation::PartyMemberSnapshot;

    fn party() -> PartySnapshot {
        let member = |character, channel| PartyMemberSnapshot {
            character: [character; 16],
            invitation_order: u64::from(character),
            presence_revision: 1,
            presence: PartyPresence::Hidden,
            channel,
        };
        PartySnapshot {
            world: [9; 16],
            character: [1; 16],
            party_id: Some([5; 16]),
            revision: Some(3),
            leader: Some([1; 16]),
            shared_xp_enabled: true,
            members: vec![member(1, Some([7; 16])), member(2, None)],
            observed_database_micros: 100,
        }
    }

    #[test]
    fn only_a_later_read_of_the_same_party_needs_no_lane() {
        let held = party();
        let later = PartySnapshot {
            observed_database_micros: 200,
            ..party()
        };
        assert!(is_same_party(&held, &later));
        assert!(!is_same_party(&later, &held), "an earlier read");

        let mut changed = vec![later.clone(); 5];
        changed[0].revision = Some(4);
        changed[1].shared_xp_enabled = false;
        changed[2].leader = Some([2; 16]);
        changed[3].members[1].presence_revision = 2;
        changed[4].members.pop();
        for stored in changed {
            assert!(!is_same_party(&held, &stored), "{stored:?}");
        }
    }
}
