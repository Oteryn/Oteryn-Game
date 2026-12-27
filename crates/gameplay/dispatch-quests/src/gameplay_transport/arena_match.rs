//! SV15 command owner. The client requests transitions; only the current carrier's
//! committed lethal projection can open the next pit. Commands take the spell
//! lane before the gate. Polls use a short gate check after reading durable state.

pub mod death_poll;
pub mod departure_poll;
pub mod pillar;
pub mod pit_exit;
pub mod pit_reset;
pub mod portal_step;
pub mod prize_chest;
pub mod timeout_poll;

use crate::durability::arena_match as durable;
use crate::durability::arena_match::MatchState;
use crate::durability::arena_match::donor;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::foundation::{CommandRef, ExactActorRef, GameSessionId};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::facts::ArenaPillarProjection as PillarProjection;
use oteryn_gameplay_dispatch_core::gameplay_transport::arena_match::LiveMatch;
use oteryn_protocol_oteryn::arena as wire;
use oteryn_protocol_oteryn::arena::ArenaAction as A;
use std::time::{Duration, Instant};

pub fn position(point: (i32, i32, i16)) -> MovementLocalPosition {
    MovementLocalPosition {
        x: point.0,
        y: point.1,
        floor: point.2,
    }
}

pub fn walkable(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    use crate::content::CollisionClass;
    use crate::content::LogicalCell;
    let cell = LogicalCell {
        x: at.x,
        y: at.y,
        z: i32::from(at.floor),
    };
    let cells = owner.movement_cells();
    cells.scope().generation_digest == runtime.content_pin().server_artifact_digest()
        && cells.index().lookup(cells.scope(), cell) == Ok(CollisionClass::Walkable)
        && (at != position(donor::KICK)
            || owner
                .bundle_map()
                .is_none_or(|map| bundle_landing_clear(owner, runtime, map, at)))
        && owner
            .door
            .try_lock()
            .is_ok_and(|doors| !doors.blocking_cells().contains(&cell))
}

pub fn bundle_landing_clear(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    map: &crate::map::boot::BundleMap,
    at: MovementLocalPosition,
) -> bool {
    use crate::map::overlay::TilePos;
    use crate::map::view::MapFacts;
    use oteryn_protocol_oteryn::world_map::MapDefinition;

    if map.overlay.runtime_scope() != runtime.binding().runtime_scope() {
        return false;
    }
    let (Ok(x), Ok(y), Some(floor)) = (
        u16::try_from(at.x),
        u16::try_from(at.y),
        i8::try_from(at.floor).ok().and_then(i8::checked_neg),
    ) else {
        return false;
    };
    // Movement callback items sit above the bundle's collision index.
    map.facts
        .movement_items(TilePos { x, y, floor })
        .iter()
        .all(|entry| {
            let MapDefinition::Item(reference) = entry.facts.definition else {
                return false;
            };
            let policy = oteryn_gameplay_dispatch_core::gameplay_transport::item_ref_admission::pinned_index(runtime, owner.active_generation)
                .and_then(|index| index.definition_at(reference))
                .and_then(|(key, revision)| {
                    owner
                        .active_generation?
                        .native_gameplay()?
                        .item_policy(key, revision)
                });
            policy.is_some_and(|policy| policy.record().attributes.blocks_movement == Some(false))
        })
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backpack {
    pub source_id: u16,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static BACKPACK: std::sync::LazyLock<Backpack> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/items/cast-backpack.json"
    ))
    .expect("invalid embedded items/cast-backpack.json")
});

#[cfg(test)]
#[test]
fn loads_backpack() {
    assert!(BACKPACK.source_id > 0);
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArenaAccess {
    pub entrance_floor: i16,
    pub entrance_x: [i32; 2],
    pub entrance_y: [i32; 2],
    pub pit_floor: i16,
    pub pit_radius: u32,
    pub reward_x: u32,
    pub reward_y: u32,
    pub summon_y: i32,
    pub award_category: u8,
    pub award: String,
}

// A malformed embedded record is a build defect.
#[allow(clippy::expect_used)]
pub static ARENA: std::sync::LazyLock<ArenaAccess> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/arenas/svargrond-access.json"
    ))
    .expect("invalid embedded encounters/arenas/svargrond-access.json")
});

#[cfg(test)]
#[test]
fn loads_arena() {
    assert!(
        ARENA.entrance_x[0] <= ARENA.entrance_x[1]
            && ARENA.entrance_y[0] <= ARENA.entrance_y[1]
            && ARENA.award.matches("{}").count() == 1
    );
}

pub struct ArenaCaller {
    pub actor: ExactActorRef,
    pub supplied: crate::durability::item_transfer::CurrentCharacterItemFence,
    pub world: crate::foundation::WorldId,
    pub channel: crate::foundation::ChannelId,
}

pub struct ArenaGroundBusy;

pub fn center(pit: u8) -> Option<MovementLocalPosition> {
    let (x, y) = *donor::CENTERS.get(usize::from(pit.checked_sub(1)?))?;
    Some(position((x, y, ARENA.pit_floor)))
}

pub fn opponent(rank: u8, pit: u8) -> Option<String> {
    Some(format!(
        "oteryn:creature.{}",
        donor::OPPONENTS
            .get(usize::from(rank.checked_sub(1)?))?
            .get(usize::from(pit.checked_sub(1)?))?
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub fn entrance_minimum() -> MovementLocalPosition {
    MovementLocalPosition {
        x: ARENA.entrance_x[0],
        y: ARENA.entrance_y[0],
        floor: ARENA.entrance_floor,
    }
}

pub fn at_entrance(at: MovementLocalPosition) -> bool {
    at.floor == ARENA.entrance_floor
        && (ARENA.entrance_x[0]..=ARENA.entrance_x[1]).contains(&at.x)
        && (ARENA.entrance_y[0]..=ARENA.entrance_y[1]).contains(&at.y)
}

pub fn in_pit(at: MovementLocalPosition, pit: u8) -> bool {
    center(pit).is_some_and(|c| {
        at.floor == c.floor
            && at.x.abs_diff(c.x) <= ARENA.pit_radius
            && at.y.abs_diff(c.y) <= ARENA.pit_radius
    })
}

pub fn admits(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    walkable(owner, runtime, at) && runtime.native_summon_cell_free(at)
}

pub fn credited_victory(
    runtime: &mut ChannelRuntimeV1,
    opponent: ExactActorRef,
    character: &[u8; 16],
) -> Option<crate::foundation::CreatureDeathOccurrenceKey> {
    let death = runtime.borrow_combat_death();
    let (key, _) = death.projected_death(opponent).ok()?;
    death
        .top_damage_character(opponent)
        .ok()?
        .filter(|winner| winner.as_bytes() == character)
        .map(|_| key)
}

#[cfg(any(test, feature = "test-support"))]
pub fn pit_exit_open(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: GameSessionId,
) -> bool {
    owner.states.arena_matches.live.lock().is_ok_and(|matches| {
        matches
            .get(&session)
            .is_some_and(|live| live.state.phase == 2)
    })
}

#[cfg(any(test, feature = "test-support"))]
pub fn expire_pit(owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>, session: GameSessionId) {
    if let Ok(mut matches) = owner.states.arena_matches.live.lock()
        && let Some(live) = matches.get_mut(&session)
    {
        live.deadline = Instant::now();
    }
}

/// Registered on the existing creature-owner cadence. A silent player cannot keep
/// a pit beyond the donor deadline; logout/death/relocation release its opponent.
pub fn tick(owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>, runtime: &mut ChannelRuntimeV1) {
    if runtime.owner_fence().is_err() {
        return;
    }
    let Ok(mut matches) = owner.states.arena_matches.live.lock() else {
        return;
    };
    matches.retain(|session, live| {
        let present = runtime.player_control_facts(live.actor, *session).is_ok();
        let inside = runtime
            .read_actor_position(live.actor)
            .is_ok_and(|p| in_pit(p.position(), live.state.pit));
        let expired = Instant::now() >= live.deadline;
        let dead = owner
            .states
            .spell_states
            .try_lock()
            .is_ok_and(|states| states.is_dead(live.actor));
        if present && inside && !expired && !dead {
            // The fenced death owner persists phase 2 before publishing it here.
            // Promoting a pending phase 1 would make its next durable poll skip it.
            if live.state.phase == 2 {
                let _ = crate::gameplay_transport::arena_match::pillar::project(
                    owner,
                    &live.state,
                    PillarProjection::Victory,
                );
            }
            return true;
        }
        // Retain the run until its fenced native departure reset settles. A
        // failed database pass must not discard the only retry owner.
        if present && !inside && !expired && !dead {
            return true;
        }
        if let Some(opponent) = live.opponent.take() {
            let _ = runtime.remove_arena_opponent(opponent);
        }
        let awaiting_reset = present && expired && !dead;
        if awaiting_reset && inside {
            let kick = position(donor::KICK);
            if !walkable(owner, runtime, kick)
                || !runtime.read_actor_position(live.actor).is_ok_and(|before| {
                    runtime
                        .relocate_arena_player(live.actor, *session, before, kick)
                        .is_ok()
                })
            {
                // Retry from the same deadline and actor on the next native tick.
                return true;
            }
        }
        let _ = crate::gameplay_transport::arena_match::pillar::project(
            owner,
            &live.state,
            PillarProjection::Release,
        );
        awaiting_reset
    });
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Exercise real database expiry quickly; production always uses donor600s.
    #[cfg(any(test, feature = "test-support"))]
    pub fn regression_arena_pit_time(&self, millis: u64) -> Option<()> {
        if millis == 0
            || millis > (u64::from(donor::PIT_SECONDS) * 1000)
            || !self.states.arena_matches.live.lock().ok()?.is_empty()
        {
            return None;
        }
        self.states
            .arena_matches
            .fixture_pit_ms
            .store(millis, std::sync::atomic::Ordering::Relaxed);
        Some(())
    }

    pub fn publish_arena_journal(
        &self,
        session: GameSessionId,
        action: A,
        result: &wire::ArenaResult,
    ) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.publish_arena_journal(action, result);
        }
    }

    pub fn recover_arena_journal(&self, session: GameSessionId, state: &MatchState) {
        if let Ok(mut sessions) = self.states.quest_sessions.lock()
            && let Some(entry) = sessions.get_mut(&session)
        {
            entry.publish_arena_progress(state.rank, state.completed);
        }
    }

    pub async fn finish_arena_quest(
        &self,
        supplied: crate::durability::item_transfer::CurrentCharacterItemFence,
        command: CommandRef,
    ) -> Option<()> {
        use crate::durability::quest_state::QuestTransitionOutcome;
        use oteryn_gameplay_quests::quest::QuestRefusal;
        use oteryn_gameplay_quests::quest::arena_completion;
        let fence = self
            .current_quest_fence(command.game_session_id())
            .await
            .ok()??;
        if fence.item_fence() != supplied {
            return None;
        }
        let copy = self
            .root
            .read_character_quest_state(self.character, fence.character_id)
            .await
            .ok()?;
        if copy
            .states()
            .get(arena_completion::QUEST)
            .is_some_and(|state| state.completed)
        {
            return Some(());
        }
        let catalogue = self.quest_catalogue.as_ref()?;
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_arena_quest_completion(
                self.root,
                self.character,
                self.holder,
                fence,
                command,
                std::sync::Arc::clone(catalogue),
                &self.premium_coordinator,
            )
            .await
            .ok()?;
        drop(slot);
        match outcome {
            QuestTransitionOutcome::Committed(_) | QuestTransitionOutcome::AlreadyCommitted(_) => {
                self.host
                    .refresh_quest_session(command.game_session_id(), false)
                    .await;
                Some(())
            }
            // Earned trophies remain claimed while a required current admission is absent.
            QuestTransitionOutcome::Refused(QuestRefusal::StageMismatch) => Some(()),
            _ => None,
        }
    }

    pub fn arena_poll_current(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        let Ok(_gate) = self.states.arena_matches.command.try_lock() else {
            return false;
        };
        current_arena_actor(runtime, actor, fence)
            && self
                .states
                .spell_states
                .try_lock()
                .is_ok_and(|states| !states.is_dead(actor))
    }

    pub async fn restore_arena_projection(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        state: &MatchState,
        now_ms: i64,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<()> {
        self.project_arena_match(actor, session, state, now_ms, permit, fence)
            .await?
            .ok()
    }

    pub async fn project_arena_match(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        state: &MatchState,
        now_ms: i64,
        permit: &SpellLanePermit,
        fence: CurrentCharacterGameplayFence,
    ) -> Option<Result<(), ArenaGroundBusy>> {
        let existing = self
            .states
            .arena_matches
            .live
            .lock()
            .ok()?
            .get(&session)
            .cloned();
        let reusable = existing.as_ref().is_some_and(|live| {
            live.actor == actor
                && live.state == *state
                && state.projection_remaining_ms(now_ms).is_some()
        });
        let mut runtime = self.runtime.lock().await;
        if !current_arena_actor(&runtime, actor, fence)
            || self
                .states
                .spell_states
                .try_lock()
                .is_ok_and(|states| states.is_dead(actor))
        {
            return None;
        }
        if reusable {
            let projection = if state.phase == 2 {
                PillarProjection::Victory
            } else {
                PillarProjection::Fighting
            };
            let _ =
                crate::gameplay_transport::arena_match::pillar::project(self, state, projection);
            return Some(Ok(()));
        }
        if let Some(remaining_ms) = state.projection_remaining_ms(now_ms) {
            let destination = center(state.pit)?;
            if !walkable(self, &runtime, destination) {
                return None;
            }
            if state.phase == 2 {
                if let Some(old) = &existing
                    && (old.state.pit != state.pit || old.state.run != state.run)
                {
                    let _ = crate::gameplay_transport::arena_match::pillar::project(
                        self,
                        &old.state,
                        PillarProjection::Release,
                    );
                }
                let _ = crate::gameplay_transport::arena_match::pillar::project(
                    self,
                    state,
                    PillarProjection::Victory,
                );
                // Crystal svargrond_arena.lua:285-313: waiting at the victory
                // portal still owns the original kick timer, including recovery.
                if let Some(opponent) = existing.and_then(|old| old.opponent) {
                    let _ = runtime.remove_arena_opponent(opponent);
                }
                self.states.arena_matches.live.lock().ok()?.insert(
                    session,
                    LiveMatch {
                        actor,
                        opponent: None,
                        state: state.clone(),
                        deadline: Instant::now() + Duration::from_millis(remaining_ms),
                    },
                );
                return Some(Ok(()));
            }
            let current = runtime.read_actor_position(actor).ok()?;
            let at = current.position();
            if !at_entrance(at)
                && !(1..=u8::try_from(donor::CENTERS.len()).ok()?).any(|pit| in_pit(at, pit))
            {
                return None;
            }
            drop(runtime);
            match crate::gameplay_transport::arena_match::pit_reset::reset_items(
                self, actor, session, permit, fence, state,
            )
            .await?
            {
                durable::ArenaPitResetOutcome::Applied => {}
                durable::ArenaPitResetOutcome::Refused => return None,
                durable::ArenaPitResetOutcome::GroundBusy => return Some(Err(ArenaGroundBusy)),
            }
            let mut runtime = self.runtime.lock().await;
            if let Some(old) = &existing
                && (old.state.pit != state.pit || old.state.run != state.run)
            {
                let _ = crate::gameplay_transport::arena_match::pillar::project(
                    self,
                    &old.state,
                    PillarProjection::Release,
                );
            }
            if !current_arena_actor(&runtime, actor, fence)
                || runtime.read_actor_position(actor) != Ok(current)
                || self.states.spell_states.try_lock().ok()?.is_dead(actor)
            {
                return None;
            }
            let _ = crate::gameplay_transport::arena_match::pillar::project(
                self,
                state,
                PillarProjection::Fighting,
            );
            crate::gameplay_transport::arena_match::pit_reset::reset_monsters(
                &mut runtime,
                actor,
                session,
                state,
            )?;
            let mut summon = destination;
            summon.y += ARENA.summon_y;
            let key = opponent(state.rank, state.pit)?;
            let target = runtime
                .spawn_arena_opponent(&key, summon, |runtime, at| Some(admits(self, runtime, at)))
                .ok()?;
            let before = runtime.read_actor_position(actor).ok()?;
            if before.position() != destination
                && runtime
                    .relocate_arena_player(actor, session, before, destination)
                    .is_err()
            {
                let _ = runtime.remove_arena_opponent(target);
                return None;
            }
            if let Some(old) = existing.as_ref()
                && let Some(opponent) = old.opponent
            {
                let _ = runtime.remove_arena_opponent(opponent);
            }
            self.states.arena_matches.live.lock().ok()?.insert(
                session,
                LiveMatch {
                    actor,
                    opponent: Some(target),
                    state: state.clone(),
                    deadline: Instant::now() + Duration::from_millis(remaining_ms),
                },
            );
        } else if state.phase == 3 || state.rank == 0 {
            let before = runtime.read_actor_position(actor).ok()?;
            let current = before.position();
            let reward_room = position(donor::REWARD_ROOM);
            let needs_relocation = (1..=u8::try_from(donor::CENTERS.len()).ok()?)
                .any(|pit| in_pit(current, pit))
                || (state.rank == 0
                    && current.floor == reward_room.floor
                    && current.x.abs_diff(reward_room.x) <= ARENA.reward_x
                    && current.y.abs_diff(reward_room.y) <= ARENA.reward_y);
            let destination = if state.phase == 3 {
                reward_room
            } else {
                position(donor::KICK)
            };
            let relocated = !needs_relocation
                || (walkable(self, &runtime, destination)
                    && runtime
                        .relocate_arena_player(actor, session, before, destination)
                        .is_ok());

            // A durable timeout can settle while the landing is blocked. Keep
            // the live owner until the pending kick can be projected.
            if state.phase != 3 && !relocated {
                return None;
            }
            if let Some(old) = self.states.arena_matches.live.lock().ok()?.remove(&session) {
                let _ = crate::gameplay_transport::arena_match::pillar::project(
                    self,
                    &old.state,
                    PillarProjection::Release,
                );
                if let Some(opponent) = old.opponent {
                    let _ = runtime.remove_arena_opponent(opponent);
                }
            }
            if !relocated {
                return None;
            }
        }
        Some(Ok(()))
    }

    pub fn arena_pit_ready(
        &self,
        runtime: &ChannelRuntimeV1,
        rank: u8,
        pit: u8,
        session: GameSessionId,
    ) -> bool {
        let Some(key) = opponent(rank, pit) else {
            return false;
        };
        if runtime.companion_policy(&key).is_err()
            || !walkable(self, runtime, position(donor::KICK))
            || !walkable(self, runtime, position(donor::REWARD_ROOM))
        {
            return false;
        }
        let Some(at) = center(pit) else {
            return false;
        };
        // Crystal svargrond_arena.lua:193-205,249-256: native spectator
        // occupancy includes players not present in this process's match registry.
        let layout = match oteryn_gameplay_quests::quest::barbarian_arena::Pit::new(pit) {
            Some(pit) => pit.layout(),
            None => return false,
        };
        let Ok(occupants) = runtime.positioned_actor_census() else {
            return false;
        };
        if layout.occupied_by_other(
            &session,
            occupants.into_iter().filter_map(|(_, at, player)| {
                let at = at.position();
                player.map(|player| (player, [at.x, at.y, -i32::from(at.floor)]))
            }),
        ) {
            return false;
        }
        let mut summon = at;
        summon.y += ARENA.summon_y;
        admits(self, runtime, at)
            && admits(self, runtime, summon)
            && self.states.arena_matches.live.lock().is_ok_and(|matches| {
                !matches
                    .iter()
                    .any(|(other, live)| *other != session && live.state.pit == pit)
            })
    }

    pub async fn arena_reward_request(
        &self,
        command: CommandRef,
        rank: u8,
        category: u8,
        choice: u8,
    ) -> Option<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
        use crate::durability::item_mint::TypedDefinitionRef;
        use crate::durability::reward_claim_mint::RewardClaimMintContent;
        use crate::durability::reward_claim_mint::RewardClaimMintRequest;
        let native = self.active_generation?.native_gameplay()?;
        let index = native.item_index()?;
        let facts = |source: u16| {
            let key = format!("oteryn:item.tibia.i{source}");
            oteryn_gameplay_items::item_ref_admission::generation_item_facts(
                native,
                &TypedDefinitionRef {
                    family: "Item".into(),
                    revision_ref: index.revision(&key)?.into(),
                    production_key: key,
                },
            )
            .ok()
        };
        let reward = donor::reward(rank, category, choice)?;
        let fence = self
            .current_quest_fence(command.game_session_id())
            .await
            .ok()??;
        let bag = self
            .root
            .read_character_backpack(self.character, fence.character_id)
            .await
            .ok()?;
        let backpack = match bag {
            Some(bag) => oteryn_gameplay_items::item_ref_admission::generation_item_facts(
                native,
                &bag.backpack.definition,
            )
            .ok()?,
            None => facts(BACKPACK.source_id)?,
        };
        let root_text = if category == ARENA.award_category {
            let name = self
                .root
                .read_character_chat_name(self.character, fence.character_id)
                .await
                .ok()??;
            Some(ARENA.award.replace("{}", name.as_str()))
        } else {
            None
        };
        let mut contents = Vec::new();
        for (source, quantity) in reward.contents {
            contents.push(RewardClaimMintContent {
                fluid_subtype: None,
                item: facts(source)?,
                quantity,
                key_number: None,
                text: None,
                charges_remaining: None,
            });
        }
        let pin = format!(
            "sha256:{}",
            native
                .source_digest()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        );
        Some(RewardClaimMintRequest {
            cooldown_hours: None,
            backpack_outputs: false,
            additional_items: Vec::new(),
            command,
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: donor::claim_key(rank, category),
                revision_ref: pin.clone(),
            },
            source_placement: format!("oteryn:svargrond-arena/reward/{rank}/{category}"),
            item: facts(reward.root)?,
            quantity: 1,
            contents,
            root_text,
            root_fluid_subtype: None,
            root_charges_remaining: None,
            backpack,
            content_revision: pin,
            ruleset_revision: crate::interaction_chest_use::entry_chest::RULESET_REVISION.into(),
            sim_revision: crate::interaction_chest_use::entry_chest::SIM_REVISION.into(),
            achievement: None,
            quest_transition: None,
            key_number: None,
        })
    }
}

pub fn current_arena_actor(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    fence: CurrentCharacterGameplayFence,
) -> bool {
    runtime.owner_fence().is_ok()
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .player_control_facts(actor, fence.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
        && runtime
            .bound_attacker_lease(actor, fence.game_session_id)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}

pub async fn arena_command_gate(
    gate: &tokio::sync::Mutex<()>,
    native_step: bool,
) -> Option<tokio::sync::MutexGuard<'_, ()>> {
    // Native STEP already owns the spell lane and must not queue for the gate.
    if native_step {
        gate.try_lock().ok()
    } else {
        Some(gate.lock().await)
    }
}

#[cfg(test)]
#[tokio::test]
async fn review7_native_step_does_not_wait_for_arena_command_gate() {
    use std::future::Future;
    use std::task::Context;
    use std::task::Poll;
    use std::task::Waker;
    let gate = tokio::sync::Mutex::new(());
    let held = gate.lock().await;
    {
        let mut step = std::pin::pin!(arena_command_gate(&gate, true));
        assert!(matches!(
            step.as_mut().poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(None)
        ));
    }
    drop(held);
    assert!(arena_command_gate(&gate, true).await.is_some());
    assert!(arena_command_gate(&gate, false).await.is_some());
}

#[cfg(test)]
#[test]
fn arena_polls_never_hold_the_command_gate_across_an_await() -> std::io::Result<()> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gameplay_transport/arena_match");
    for file in std::fs::read_dir(path)? {
        let file = file?;
        if file.file_name().to_string_lossy().ends_with("_poll.rs") {
            let source = std::fs::read_to_string(file.path())?;
            // Polls must call the synchronous fence check. A guard must never
            // enter a poll future, so future durability reads are covered too.
            let tokens: String = source.chars().filter(|c| !c.is_whitespace()).collect();
            assert!(
                !tokens.contains("arena_matches.command")
                    && !tokens.contains("arena_command_gate("),
                "{} acquires the arena command gate directly",
                file.path().display()
            );
        }
    }
    Ok(())
}
