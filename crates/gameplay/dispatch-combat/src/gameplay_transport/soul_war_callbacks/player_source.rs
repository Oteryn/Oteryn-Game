//! One private current-caster DATA snapshot in an existing real command read.

use crate::content::QualifiedNativeEntryRoom;
use crate::durability::admission_journal::party_target_binding::{
    CurrentVisibleActorObservation, observe_current_visible_actor_for_source_read,
};
use crate::durability::spell_item_transaction::SpellItemAuthority;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::actor_spell::native_combat_cast::cast_reads::CastReads;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::SOUL_ROOMS;
use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::qualifies_source;
use oteryn_gameplay_entities::carrier::soul_war_player_source::{
    CurrentSoulWarPlayerSourceProof, SoulWarPlayerSourceFacts, SoulWarPlayerSourceOrigin,
    SoulWarRealmMonster as Realm, source_proof_seal,
};
use sqlx::{Postgres, Transaction};

pub struct PlayerSourceSnapshot {
    pub binding:
        oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Binding,
    pub client: [u8; 32],
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub character: [u8; 16],
    pub lease: u64,
    pub command: Option<CommandRef>,
    pub now: u64,
    pub position: MovementLocalPosition,
    pub facts: SoulWarPlayerSourceFacts,
}

impl source_proof_seal::Sealed for PlayerSourceSnapshot {}

impl CurrentSoulWarPlayerSourceProof for PlayerSourceSnapshot {
    fn current_facts(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
        command: Option<CommandRef>,
        now: u64,
    ) -> Option<SoulWarPlayerSourceFacts> {
        let lease = runtime.bound_attacker_lease(actor, session).ok()?;
        (self.binding == oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(runtime)
            && self.client == runtime.content_pin().client_artifact_digest()
            && self.actor == actor
            && self.session == session
            && self.command == command
            && self.now == now
            && self.character == *lease.character_id().as_bytes()
            && self.lease == lease.generation()
            && runtime.read_actor_position(actor).ok()?.position() == self.position
            && (self.facts.origin != SoulWarPlayerSourceOrigin::Combat
                || runtime
                    .player_control_facts(actor, session)
                    .ok()?
                    .control_loss
                    .is_none()))
        .then_some(self.facts)
    }
}

pub fn realm(
    geometry: Option<
        oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry,
    >,
    position: MovementLocalPosition,
) -> Option<Realm> {
    let geometry = geometry?;
    if !geometry.contains(position) {
        return None;
    }
    if matches!(geometry, oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::Boss(_)) {
        return Some(Realm::DreadfulHarvester);
    }
    let p = geometry.source_position(position)?;
    let inside = |(x0, y0, z0, x1, y1, z1): (i32, i32, i16, i32, i32, i16)| {
        (x0..=x1).contains(&p.x) && (y0..=y1).contains(&p.y) && (z0..=z1).contains(&p.floor)
    };
    [
        (SOUL_ROOMS.brachiodemon, Realm::Brachiodemon),
        (SOUL_ROOMS.bony_sea_devil, Realm::BonySeaDevil),
        (SOUL_ROOMS.cloak_of_terror, Realm::CloakOfTerror),
        // Accepted Q2a repairs the donor's reversed Rotten Wasteland x corners.
        (SOUL_ROOMS.branchy_crawler, Realm::BranchyCrawler),
        (SOUL_ROOMS.many_faces, Realm::ManyFaces),
    ]
    .into_iter()
    .find_map(|(bounds, kind)| inside(bounds).then_some(kind))
}

/// Where the caster stands in the Soul War, from the pinned map alone.
pub fn current_realm(
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    position: MovementLocalPosition,
) -> Result<Option<Realm>, crate::durability::DurabilityError> {
    let geometry = if let Some(role) = room.pinned_activity_source_room().filter(|role| {
        oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::boss_room(
            *role,
        )
    }) {
        if runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
        {
            return Err(crate::durability::DurabilityError::Unavailable);
        }
        Some(oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::Boss(role))
    } else {
        active
            .qualify_published_world_context(room, runtime.content_pin())
            .map(|proof| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::World(proof.source_frame()))
    };
    Ok(realm(geometry, position))
}

/// The caster whose taints [`publish_command_source`] will ask for, to read them before the
/// owner holds its guards. `None`: it asks for none here.
pub fn plan_command_source(
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<CurrentVisibleActorObservation> {
    if !qualifies_source(runtime, active.native_gameplay()?) {
        return None;
    }
    let position = runtime.read_actor_position(actor).ok()?.position();
    current_realm(active, room, runtime, position).ok()??;
    observe_current_visible_actor_for_source_read(runtime, actor, session)
}

#[allow(clippy::too_many_arguments)]
pub async fn publish_command_source(
    reads: &mut CastReads<'_, '_>,
    authority: &SpellItemAuthority,
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    now: u64,
) -> Result<(), crate::durability::DurabilityError> {
    let refuse = || crate::durability::DurabilityError::Unavailable;
    let native = active.native_gameplay().ok_or_else(refuse)?;
    if !qualifies_source(runtime, native) {
        return Ok(());
    }
    let session = authority.game_session_id();
    let command = authority.command();
    let position = runtime
        .read_actor_position(actor)
        .map_err(|_| refuse())?
        .position();
    let realm = current_realm(active, room, runtime, position)?;
    let taints = if realm.is_none() {
        0
    } else if let Some(facts) = reads.facts() {
        let taints = facts
            .soul_war_taints(&[(actor, session)])
            .ok_or_else(refuse)?;
        taints
            .iter()
            .find(|taint| (taint.actor, taint.session) == (actor, session))
            .ok_or_else(refuse)?
            .count_at_use()
    } else {
        let tx = reads.stored().ok_or_else(refuse)?;
        crate::durability::spell_item_transaction::read_current_soul_war_caster_taints_in_transaction(
            tx,authority,runtime,actor).await.map_err(|_|refuse())?.count
    };
    let state = states.get(runtime, actor, session).ok_or_else(refuse)?;
    let lease = runtime
        .bound_attacker_lease(actor, session)
        .map_err(|_| refuse())?;
    if lease.character_id().as_bytes() != &authority.character_id_bytes() {
        return Err(refuse());
    }
    let proof = PlayerSourceSnapshot {
        binding:
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(
                runtime,
            ),
        client: runtime.content_pin().client_artifact_digest(),
        actor,
        session,
        character: *lease.character_id().as_bytes(),
        lease: lease.generation(),
        command: Some(command),
        now,
        position,
        facts: SoulWarPlayerSourceFacts {
            vocation: state.facts.vocation,
            taints,
            realm,
            before_revision: state.revision(),
            origin: SoulWarPlayerSourceOrigin::Combat,
        },
    };
    runtime
        .install_current_soul_war_player_source(actor, session, Some(command), now, &proof)
        .map_err(|_| refuse())
}

/// Refresh only actual periodic lineage sources, once per current field/condition pass.
/// The caller gathers DATA before any HP publication; the canonical reader proves
/// each visible session independently in this same scope transaction.
#[allow(clippy::too_many_arguments)]
pub async fn publish_sources(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &crate::durability::spell_item_transaction::SpellItemScopeAuthority,
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    sources: &[ExactActorRef],
    now: u64,
) -> Result<(), crate::durability::DurabilityError> {
    let Some((prepared, actors)) =
        prepare_condition_sources(active, room, runtime, states, sources)?
    else {
        return Ok(());
    };
    for page in actors.chunks(64) {
        let facts =
            crate::durability::quest_state::soul_war::read_current_soul_war_taints_in_transaction(
                tx, root, authority, runtime, page,
            )
            .await?;
        prepared.install(runtime, &facts, now)?;
    }
    Ok(())
}

/// The lineage sources of one field pass that are present now.
pub struct ConditionSources {
    pub geometry: Option<
        oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry,
    >,
    pub present: std::collections::BTreeMap<
        [u8; 16],
        (ExactActorRef, GameSessionId, crate::spell::Vocation, u64),
    >,
}

pub type PresentConditionSources = Option<(ConditionSources, Vec<(ExactActorRef, GameSessionId)>)>;

pub fn prepare_condition_sources(
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    sources: &[ExactActorRef],
) -> Result<PresentConditionSources, crate::durability::DurabilityError> {
    let refuse = || crate::durability::DurabilityError::Unavailable;
    let Some(native) = active.native_gameplay() else {
        return Ok(None);
    };
    if !qualifies_source(runtime, native) || sources.is_empty() {
        return Ok(None);
    }
    let geometry = room
        .pinned_activity_source_room()
        .filter(|role| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::boss_room(*role))
        .map(oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::Boss)
        .or_else(|| {
            active
                .qualify_published_world_context(room, runtime.content_pin())
                .map(|proof| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::World(proof.source_frame()))
        });
    // A transient index of this held state's actual identities avoids an
    // O(source-count * present-player-count) scan in a dense World pass.
    let wanted: std::collections::BTreeSet<_> = sources
        .iter()
        .map(|actor| actor.placement_identity())
        .collect();
    let mut present = std::collections::BTreeMap::new();
    for (actor, session, state) in &states.actors {
        let key = actor.placement_identity();
        if !wanted.contains(&key) || runtime.player_control_facts(*actor, *session).is_err() {
            continue;
        }
        if present
            .insert(
                key,
                (*actor, *session, state.facts.vocation, state.revision()),
            )
            .is_some()
        {
            return Err(refuse());
        }
    }
    let mut actors = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for &actor in sources {
        let key = actor.placement_identity();
        let Some(&(actual, session, _, _)) = present.get(&key) else {
            continue;
        };
        if actual != actor {
            return Err(refuse());
        }
        if seen.insert(key) {
            actors.push((actor, session));
        }
    }
    Ok(Some((ConditionSources { geometry, present }, actors)))
}

impl ConditionSources {
    pub fn install(
        &self,
        runtime: &mut ChannelRuntimeV1,
        facts: &[crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts],
        now: u64,
    ) -> Result<(), crate::durability::DurabilityError> {
        let refuse = || crate::durability::DurabilityError::Unavailable;
        for fact in facts {
            let &(actual, session, vocation, before_revision) = self
                .present
                .get(&fact.actor.placement_identity())
                .ok_or_else(refuse)?;
            if actual != fact.actor || session != fact.session {
                return Err(refuse());
            }
            let position = runtime
                .read_actor_position(fact.actor)
                .map_err(|_| refuse())?
                .position();
            let lease = runtime
                .bound_attacker_lease(fact.actor, fact.session)
                .map_err(|_| refuse())?;
            if lease.character_id().as_bytes() != &fact.character {
                return Err(refuse());
            }
            let proof = PlayerSourceSnapshot {
                binding: oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(runtime),
                client: runtime.content_pin().client_artifact_digest(),
                actor: fact.actor,
                session: fact.session,
                character: fact.character,
                lease: lease.generation(),
                command: None,
                now,
                position,
                facts: SoulWarPlayerSourceFacts {
                    vocation,
                    taints: fact.count_at_use(),
                    realm: realm(self.geometry, position),
                    before_revision,
                    origin: SoulWarPlayerSourceOrigin::Condition,
                },
            };
            runtime
                .install_current_soul_war_player_source(fact.actor, fact.session, None, now, &proof)
                .map_err(|_| refuse())?;
        }
        Ok(())
    }
}

/// The same proofs from the taints in memory. A player the copy lacks stops
/// this field pass before any HP change; the next turn has the row.
pub fn publish_condition_sources_from_facts(
    facts: &crate::durability::monster_turn_facts::MonsterTurnFacts,
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    sources: &[ExactActorRef],
    now: u64,
) -> Result<(), crate::durability::DurabilityError> {
    let Some((prepared, actors)) =
        prepare_condition_sources(active, room, runtime, states, sources)?
    else {
        return Ok(());
    };
    let taints = facts
        .soul_war_taints(&actors)
        .ok_or(crate::durability::DurabilityError::Unavailable)?;
    prepared.install(runtime, &taints, now)
}

#[allow(clippy::too_many_arguments)]
pub async fn publish_condition_sources(
    tx: &mut Transaction<'_, Postgres>,
    root: &crate::durability::DurabilityRoot,
    authority: &crate::durability::spell_item_transaction::SpellItemScopeAuthority,
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    sources: &[ExactActorRef],
    now: u64,
) -> Result<(), crate::durability::DurabilityError> {
    publish_sources(
        tx, root, authority, active, room, runtime, states, sources, now,
    )
    .await
}

/// Install previously read DATA only after the held auto-attack lineage is revalidated.
pub fn publish_auto_source(
    active: &crate::content::ActiveGeneration,
    room: &QualifiedNativeEntryRoom,
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    fact: &crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts,
    lineage: CommandRef,
    now: u64,
) -> Option<()> {
    let geometry = room
        .pinned_activity_source_room()
        .filter(|role| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::boss_room(*role))
        .map(oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::Boss)
        .or_else(|| {
            active
                .qualify_published_world_context(room, runtime.content_pin())
                .map(|proof| oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry::World(proof.source_frame()))
        });
    let position = runtime.read_actor_position(fact.actor).ok()?.position();
    let lease = runtime
        .bound_attacker_lease(fact.actor, fact.session)
        .ok()?;
    if lease.character_id().as_bytes() != &fact.character {
        return None;
    }
    let state = states.get(runtime, fact.actor, fact.session)?;
    let proof = PlayerSourceSnapshot {
        binding:
            oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(
                runtime,
            ),
        client: runtime.content_pin().client_artifact_digest(),
        actor: fact.actor,
        session: fact.session,
        character: fact.character,
        lease: lease.generation(),
        command: Some(lineage),
        now,
        position,
        facts: SoulWarPlayerSourceFacts {
            vocation: state.facts.vocation,
            taints: fact.count_at_use(),
            realm: realm(geometry, position),
            before_revision: state.revision(),
            origin: SoulWarPlayerSourceOrigin::Combat,
        },
    };
    runtime
        .install_current_soul_war_player_source(
            fact.actor,
            fact.session,
            Some(lineage),
            now,
            &proof,
        )
        .ok()
}

/// Reuse the same current Quest read that prepared this native monster pass.
/// The proof grants only caster DATA; reflection retains its independent stream
/// identity and never borrows a player command or changes the physical caster.
pub fn publish_reflection_sources(
    runtime: &mut ChannelRuntimeV1,
    states: &ChannelSpellStates,
    geometry: oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::Geometry,
    players: &[crate::durability::quest_state::soul_war::CurrentSoulWarTaintFacts],
    now: u64,
) -> Result<(), ()> {
    let mut by_actor = std::collections::BTreeMap::new();
    for fact in players {
        if by_actor
            .insert(fact.actor.placement_identity(), fact)
            .is_some()
        {
            return Err(());
        }
    }
    for (actor, session) in
        crate::gameplay_transport::soul_war_callbacks::taints::source_player_census(
            runtime, states,
        )?
    {
        let position = runtime
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position();
        let lease = runtime
            .bound_attacker_lease(actor, session)
            .map_err(|_| ())?;
        let realm = realm(Some(geometry), position);
        let taints = if realm.is_some() {
            let Some(fact) = by_actor.get(&actor.placement_identity()).filter(|fact| {
                fact.actor == actor
                    && fact.session == session
                    && &fact.character == lease.character_id().as_bytes()
            }) else {
                continue;
            };
            fact.count_at_use()
        } else {
            0
        };
        let state = states.get(runtime, actor, session).ok_or(())?;
        let proof = PlayerSourceSnapshot {
            binding: oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::taints::binding(runtime),
            client: runtime.content_pin().client_artifact_digest(),
            actor,
            session,
            character: *lease.character_id().as_bytes(),
            lease: lease.generation(),
            command: None,
            now,
            position,
            facts: SoulWarPlayerSourceFacts {
                vocation: state.facts.vocation,
                taints,
                realm,
                before_revision: state.revision(),
                origin: SoulWarPlayerSourceOrigin::Reflection,
            },
        };
        runtime
            .install_current_soul_war_player_source(actor, session, None, now, &proof)
            .map_err(|_| ())?;
    }
    Ok(())
}
