//! W17: Drome uses the existing fenced arena route and physical creature owner.
//! Rules: docs/reference/tibia-manual/combat.md:249-284. Svargrond deaths retain
//! ordinary penalties: Crystal 201189f data-crystal/scripts/quests/arena/
//! creaturescripts_player_death.lua:2-5 only clears PitDoor; no loss exemption.

pub mod modifiers;

use crate::durability::tibiadrome as rules;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};

pub fn walkable(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> bool {
    crate::gameplay_transport::arena_match::walkable(owner, runtime, at)
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drome_exit(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        ending: bool,
    ) -> bool {
        let mut runtime = self.runtime.lock().await;
        {
            let Ok(live) = self.states.tibiadrome.live.lock() else {
                return false;
            };
            if live.get(&session).is_none_or(|l| l.actor != actor) {
                return true;
            }
        }

        let Ok(mut states) = self.states.spell_states.try_lock() else {
            return false;
        };
        let Ok(mut live) = self.states.tibiadrome.live.lock() else {
            return false;
        };
        let Some(current) = live.get(&session).filter(|l| l.actor == actor) else {
            return true;
        };
        let death = states.player_death(&runtime, actor, session);
        if death.is_some() && !ending {
            // A live transport must emit the lethal delta before the cadence
            // consumes the defeat. Keep the actor and its occurrence for that turn.
            return true;
        }
        if !walkable(self, &runtime, current.origin)
            || runtime.assert_actor_spell_unreserved(actor).is_err()
            || states.has_pending_spell_commit(actor, session)
        {
            return false;
        }
        let Ok(at) = runtime.read_actor_position(actor) else {
            return false;
        };
        if runtime
            .return_tibiadrome_player(actor, session, at, current.origin)
            .is_err()
        {
            return false;
        }
        if let Some(death) = death
            && states
                .respawn(&runtime, actor, session, death.occurrence, self.owner_now())
                .is_none()
        {
            return false;
        }
        let Some(next) = states
            .get(&runtime, actor, session)
            .and_then(|s| s.after_drome_exit(current.health, current.mana))
        else {
            return false;
        };
        if !states.commit(&runtime, actor, session, next) {
            return false;
        }
        let Some(current) = live.remove(&session) else {
            return false;
        };
        if !live.values().any(|l| !l.ended && l.run == current.run)
            && let Ok(mut battle) = current.battle.lock()
        {
            for opponent in battle.opponents.drain(..) {
                let _ = runtime.remove_arena_opponent(opponent);
            }
            battle.ended = true;
        }
        runtime.set_tibiadrome(actor, false).is_ok()
    }

    pub async fn drome_death(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        death: crate::monster_combat_lane::native_ticks::PlayerDeath,
    ) -> Option<(u64, oteryn_protocol_oteryn::actor_spell::ActorVitals)> {
        let mut runtime = self.runtime.lock().await;
        if !runtime.is_tibiadrome(actor) {
            return None;
        }
        let mut spells = self.states.spell_states.try_lock().ok()?;
        let mut live = self.states.tibiadrome.live.lock().ok()?;
        let current = live.get_mut(&session).filter(|l| l.actor == actor)?;
        if !walkable(self, &runtime, current.origin) {
            return None;
        }
        let at = runtime.read_actor_position(actor).ok()?;
        runtime
            .relocate_arena_player(actor, session, at, current.origin)
            .ok()?;
        current.ended = true;
        let _result =
            spells.respawn(&runtime, actor, session, death.occurrence, self.owner_now())?;
        if let Some(mut next) = spells
            .get(&runtime, actor, session)?
            .after_drome_exit(current.health, current.mana)
        {
            next.drome_practice = true;
            let result = (next.revision(), next.vitals());
            return spells
                .commit(&runtime, actor, session, next)
                .then_some(result);
        }
        None
    }
}

pub fn at_hall(at: MovementLocalPosition) -> bool {
    crate::gameplay_transport::arena_match::at_entrance(at)
}

pub fn entry_room(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    at: MovementLocalPosition,
) -> Option<Vec<MovementLocalPosition>> {
    // Oteryn's current gathering area remains in the admitted Svargrond hall.
    // Manual combat.md:267,274-276 requires space for17 opponents and100
    // warned tiles; an artificial square ring refuses the genuine irregular map.
    if !at_hall(at) {
        return None;
    }
    let cells = battle_cells(owner, runtime, at);
    let maximum = rules::monster_count(5)?;
    (cells.len() >= 100
        && cells
            .iter()
            .filter(|cell| runtime.native_summon_cell_free(**cell))
            .take(maximum)
            .count()
            == maximum)
        .then_some(cells)
}

/// At most169 cells. Every candidate has a qualified same-floor route from the
/// gathering cell; a walkable island behind source walls is not a spawn point.
pub fn battle_cells(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &ChannelRuntimeV1,
    center: MovementLocalPosition,
) -> Vec<MovementLocalPosition> {
    use std::collections::BTreeSet;
    use std::collections::VecDeque;
    if !walkable(owner, runtime, center) {
        return Vec::new();
    }
    let mut seen = BTreeSet::from([(center.x, center.y)]);
    let mut pending = VecDeque::from([center]);
    let mut cells = Vec::new();
    while let Some(at) = pending.pop_front() {
        cells.push(at);
        for (dx, dy) in [(0_i32, -1_i32), (-1, 0), (0, 1), (1, 0)] {
            let (Some(x), Some(y)) = (at.x.checked_add(dx), at.y.checked_add(dy)) else {
                continue;
            };
            if x.abs_diff(center.x) > 6 || y.abs_diff(center.y) > 6 || seen.contains(&(x, y)) {
                continue;
            }
            let next = MovementLocalPosition {
                x,
                y,
                floor: center.floor,
            };
            if walkable(owner, runtime, next) {
                seen.insert((x, y));
                pending.push_back(next);
            }
        }
    }
    // The manual leaves exact spawn offsets to room content. Prefer distant
    // qualified cells, with stable coordinates breaking ties, rather than walls.
    cells.sort_by_key(|cell| {
        (
            std::cmp::Reverse(cell.x.abs_diff(center.x).max(cell.y.abs_diff(center.y))),
            cell.y,
            cell.x,
        )
    });
    cells
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drome_reward_request(
        &self,
        command: CommandRef,
        claim_key: String,
        item: u16,
    ) -> Option<crate::durability::reward_claim_mint::RewardClaimMintRequest> {
        use crate::durability::item_mint::TypedDefinitionRef;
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
            None => facts(DROME_HALL.container)?,
        };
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
            root_charges_remaining: None,
            root_fluid_subtype: None,
            additional_items: Vec::new(),
            command,
            claim: TypedDefinitionRef {
                family: "RewardClaim".into(),
                production_key: claim_key,
                revision_ref: pin.clone(),
            },
            source_placement: DROME_HALL.potion_source.into(),
            item: facts(item)?,
            quantity: 1,
            contents: Vec::new(),
            root_text: None,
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

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn drome_sync(&self, session: GameSessionId, ending: bool) -> bool {
        let _gate = self.states.tibiadrome.command.lock().await;
        let snapshot = {
            let mut runtime = self.runtime.lock().await;
            self.host.tick(&mut runtime);
            let Ok(mut live) = self.states.tibiadrome.live.lock() else {
                return false;
            };
            let Some(current) = live.get_mut(&session) else {
                return true;
            };
            if ending {
                current.ended = true;
            }
            let Ok(battle) = current.battle.lock() else {
                return false;
            };
            if !ending && !current.ended && !battle.ended && battle.clears <= current.persisted {
                return true;
            }
            (
                current.actor,
                current.run,
                battle.clears,
                if battle.clears > 0 {
                    battle.completed + 1
                } else {
                    0
                },
                current.ended || battle.ended,
                battle.wave,
            )
        };
        let mut fence = match self.current_quest_fence(session).await {
            Ok(Some(fence)) => fence,
            Ok(None) if ending => return self.drome_exit(snapshot.0, session, true).await,
            _ => return false,
        };
        let mut slot = self.revision_sequencer.acquire(fence.character_id).await;
        let Ok(revision) = slot.cursor(self.root, self.character).await else {
            return false;
        };
        fence.expected_character_revision = revision;
        if self
            .root
            .settle_tibiadrome(
                self.character,
                self.holder,
                fence,
                rules::RunUpdate {
                    run: snapshot.1,
                    completed: snapshot.2,
                    level: snapshot.3,
                    ended: snapshot.4,
                    wave: snapshot.5,
                },
            )
            .await
            .is_err()
        {
            return false;
        }
        if snapshot.4 {
            return self.drome_exit(snapshot.0, session, ending).await;
        } else if let Ok(mut live) = self.states.tibiadrome.live.lock()
            && let Some(current) = live.get_mut(&session).filter(|l| l.run == snapshot.1)
        {
            current.persisted = current.persisted.max(snapshot.2);
        }
        true
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn drome_item_changes_allowed(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        cells: impl Iterator<Item = crate::spell::chain::TilePosition>,
    ) -> bool {
        // oteryn-choice: the qualified Channel room cannot export persistent spell
        // Items. Damage/healing runes remain usable; world-item spells are refused
        // through their existing atomic new-write rollback until an ephemeral Item
        // owner is qualified. Outsiders cannot place fields into the reserved room.
        if runtime.is_tibiadrome(actor) {
            return false;
        }
        let Ok(live) = self.states.tibiadrome.live.lock() else {
            return false;
        };
        for cell in cells {
            for current in live.values().filter(|l| !l.ended) {
                let Ok(battle) = current.battle.lock() else {
                    return false;
                };
                if !battle.ended
                    && cell.floor == battle.center.floor
                    && cell.x.abs_diff(battle.center.x) <= 6
                    && cell.y.abs_diff(battle.center.y) <= 6
                {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DromeHall<'a> {
    pub container: u16,
    pub potion_source: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static DROME_HALL: std::sync::LazyLock<DromeHall<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../content/encounters/tibiadrome-hall.json"
    ))
    .expect("invalid tibiadrome-hall content")
});

#[test]
pub fn loads_drome_hall() {
    std::sync::LazyLock::force(&DROME_HALL);
    assert!(crate::gameplay_transport::arena_match::at_entrance(
        crate::gameplay_transport::arena_match::entrance_minimum()
    ));
}
