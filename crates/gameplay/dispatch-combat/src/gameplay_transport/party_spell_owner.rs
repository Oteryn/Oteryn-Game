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
use crate::spell::cast::PlayerSpellState;
use crate::spell::chain::{ChainCreature, TilePosition};
use crate::spell::harmony::SereneWorld;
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
