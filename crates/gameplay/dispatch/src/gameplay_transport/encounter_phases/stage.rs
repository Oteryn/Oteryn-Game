//! What a room fight reads from the world around its runtime, and what it publishes.
use super::*;
use crate::gameplay_transport::paced_movement::special_movement::tile_entries;
use crate::map::boot::BundleMap;
use crate::spell::Vocation;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world::map::overlay::TilePos;

pub(super) type Player = (
    ExactActorRef,
    crate::foundation::MovementPositionSnapshot,
    Option<GameSessionId>,
);

pub(super) const SAY: u8 = 36;
pub(super) const YELL: u8 = 37;

/// Everything outside the runtime that a fight tick asks for.
#[allow(clippy::type_complexity)]
pub(super) struct Stage<'a> {
    pub inside: &'a dyn Fn(MovementLocalPosition) -> bool,
    pub dead: &'a dyn Fn(ExactActorRef) -> bool,
    pub walkable: &'a dyn Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    pub eject: &'a dyn Fn(
        &mut ChannelRuntimeV1,
        Vec<Player>,
        MovementLocalPosition,
    ) -> Result<(), CarrierError>,
    /// The appearance of the mirror now on this tile, if one of the given ids is there.
    pub mirror: &'a dyn Fn(Position, [u16; 4]) -> Option<u16>,
    /// The base vocation of a player, by its content key.
    pub vocation:
        &'a dyn Fn(&ChannelRuntimeV1, ExactActorRef, GameSessionId) -> Option<&'static str>,
}

impl Stage<'_> {
    /// Living players with a session inside the room.
    pub(super) fn players(&self, runtime: &ChannelRuntimeV1) -> Result<Vec<Player>, CarrierError> {
        Ok(runtime
            .positioned_melee_player_rows()?
            .into_iter()
            .filter(|(actor, at, session)| {
                session.is_some() && !(self.dead)(*actor) && (self.inside)(at.position())
            })
            .collect())
    }
}

/// One presentation or map effect of a tick, published after the fight ran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Cue {
    Say(ExactActorRef, u8, &'static str),
    /// Words over a tile; the actor only lends the voice.
    Cry(ExactActorRef, MovementLocalPosition, u8, &'static str),
    Effect(MovementLocalPosition, u16),
    /// A fight-owned item on a tile.
    Item {
        at: MovementLocalPosition,
        appearance: u16,
        remove: bool,
    },
    /// Transform the ground of a tile.
    Ground {
        at: Position,
        appearance: u16,
    },
    /// Transform the mirror on a tile. The look 0 stands for an object that is away.
    Mirror {
        at: Position,
        ids: [u16; 4],
        appearance: u16,
    },
}

fn local(at: Position) -> MovementLocalPosition {
    super::opposed_forces::local(at)
}

fn tile(at: MovementLocalPosition) -> Option<TilePos> {
    Some(TilePos {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

fn bundle(cells: &crate::content::NativeEntryMovementCells) -> Option<&BundleMap> {
    match cells.index() {
        crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) => {
            Some(index.map())
        }
        _ => None,
    }
}

fn mirror_at(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<(u64, u16)> {
    tile_entries(map, local(at))?
        .entries
        .into_iter()
        .find(|(_, facts)| ids.contains(&facts.appearance_id))
        .map(|(key, facts)| (key, facts.appearance_id))
}

/// Hide the object of the map with one of these looks, together with its collision.
fn take_away(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<bool> {
    let (key, facts) = tile_entries(map, local(at))?
        .entries
        .into_iter()
        .find(|(_, facts)| ids.contains(&facts.appearance_id))?;
    let revision = map.facts.object_revision(key);
    Some(
        map.facts
            .apply_quest_callback(key, revision, facts, &[key], &[], false, None),
    )
}

/// Show the hidden object of the map again that had this look first.
fn bring_back(map: &BundleMap, at: Position, appearance: u16) -> Option<bool> {
    let pos = tile(local(at))?;
    let stack = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let objects = stack.ids().iter().zip(stack.depths());
    for (ordinal, (&id, _)) in (0_u8..).zip(objects.filter(|(_, depth)| **depth == 0)) {
        let key = crate::map::view::placement_key(pos, ordinal)?;
        if map.facts.base_hidden(key)
            && map.facts.quest_callback_base_appearance(pos, ordinal, id) == Some(appearance)
        {
            let now = map.facts.base_entry(pos, ordinal, id)?;
            let facts = if now.appearance_id == appearance {
                now
            } else {
                map.facts.movement_item_facts(appearance)?
            };
            let revision = map.facts.object_revision(key);
            return Some(map.facts.apply_quest_callback(
                key,
                revision,
                facts,
                &[key],
                &[],
                true,
                None,
            ));
        }
    }
    None
}

/// An object that lies on the tile as a ground Item, such as the vortex that a corrupted
/// soul leaves behind.
fn ground_item(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<u16> {
    let stack =
        crate::map::view::compose_tile(&map.overlay, &map.facts, tile(local(at))?).ok()??;
    stack
        .entries
        .iter()
        .map(|entry| entry.facts.appearance_id)
        .find(|id| ids.contains(id))
}

/// The vocation before its promotion.
pub(in crate::gameplay_transport) const fn base_vocation(
    vocation: Vocation,
) -> Option<&'static str> {
    match vocation {
        Vocation::None => None,
        Vocation::Druid | Vocation::ElderDruid => Some("druid"),
        Vocation::Sorcerer | Vocation::MasterSorcerer => Some("sorcerer"),
        Vocation::Knight | Vocation::EliteKnight => Some("knight"),
        Vocation::Paladin | Vocation::RoyalPaladin => Some("paladin"),
        Vocation::Monk | Vocation::ExaltedMonk => Some("monk"),
    }
}

/// Run one fight tick against the live room.
pub(super) fn drive(
    states: &ChannelSpellStates,
    room: &Encounter,
    cells: &crate::content::NativeEntryMovementCells,
    run: impl FnOnce(&Stage<'_>) -> Result<bool, CarrierError>,
) -> Result<bool, CarrierError> {
    let inside = |at| crate::gameplay_transport::quest_callbacks::room_contains(room, at);
    let dead = |actor| states.is_dead(actor);
    let walkable = |runtime: &ChannelRuntimeV1, at| super::placement(cells, runtime, at);
    let eject = |runtime: &mut ChannelRuntimeV1, players: Vec<Player>, to| {
        super::eject_room(runtime, cells, players, to)
    };
    let mirror = |at, ids| {
        let map = bundle(cells)?;
        mirror_at(map, at, ids)
            .map(|found| found.1)
            .or_else(|| ground_item(map, at, ids))
    };
    let vocation = |runtime: &ChannelRuntimeV1, actor, session| {
        base_vocation(
            states
                .get(runtime, actor, session)?
                .character_facts()
                .vocation,
        )
    };
    run(&Stage {
        inside: &inside,
        dead: &dead,
        walkable: &walkable,
        eject: &eject,
        mirror: &mirror,
        vocation: &vocation,
    })
}

pub(super) fn publish(
    cells: &crate::content::NativeEntryMovementCells,
    runtime: &ChannelRuntimeV1,
    owner: u64,
    cues: Vec<Cue>,
) {
    if let Some(map) = bundle(cells) {
        publish_map(map, runtime, owner, cues);
    }
}

pub(super) fn publish_map(map: &BundleMap, runtime: &ChannelRuntimeV1, owner: u64, cues: Vec<Cue>) {
    for cue in cues {
        // Presentation is best effort: a refused cue never stops the fight.
        match cue {
            Cue::Say(speaker, talk, text) => {
                if let Some(line) =
                    crate::map::facts::MovementSpeech::capture_monster(runtime, speaker, talk, text)
                {
                    map.facts.emit_movement_speech(line);
                }
            }
            Cue::Cry(speaker, at, talk_type, text) => {
                if let Some(position) = tile(at) {
                    map.facts
                        .emit_movement_speech(crate::map::facts::MovementSpeech {
                            speaker,
                            position,
                            talk_type,
                            text: text.into(),
                            captured_name: None,
                        });
                }
            }
            Cue::Effect(at, effect) => {
                if let Some(at) = tile(at) {
                    map.facts.emit_movement_effect(at, effect);
                }
            }
            Cue::Item {
                at,
                appearance,
                remove,
            } => {
                if let Some(at) = tile(at) {
                    map.facts
                        .project_encounter_item(owner, at, appearance, false, remove);
                }
            }
            Cue::Ground { at, appearance } => {
                if let Some(&(key, _)) = tile_entries(map, local(at))
                    .as_ref()
                    .and_then(|tile| tile.entries.first())
                {
                    map.facts.transform_movement_item(key, appearance);
                }
            }
            Cue::Mirror {
                at,
                ids,
                appearance,
            } => {
                if ids[0] == 0 {
                    bring_back(map, at, appearance);
                } else if appearance == 0 {
                    take_away(map, at, ids);
                } else if let Some((key, _)) = mirror_at(map, at, ids) {
                    map.facts.transform_movement_item(key, appearance);
                }
            }
        }
    }
}

/// Runtime, player and room fixtures of the fight tick tests.
#[cfg(test)]
pub(super) mod fixture {
    use super::{Player, Position, Stage};
    use crate::content::creature_policy::{
        CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureExactRatio, CreatureFlags,
    };
    use crate::foundation::{
        ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    };
    use oteryn_gameplay_domain::domain::carrier_values::CarrierError;
    use oteryn_gameplay_entities::carrier::OwnerDamageCommand;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    pub(in super::super) fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 13 }
    }

    pub(in super::super) fn spot(x: u16, y: u16) -> Position {
        Position { x, y, floor: -13 }
    }

    fn policy(key: &str, maximum_health: i64) -> CompiledCreaturePolicy {
        CompiledCreaturePolicy {
            definition_key: key.into(),
            definition_revision: "test:boss".into(),
            display_name: "Test".into(),
            maximum_health,
            forge_difficulty: None,
            base_speed: 100,
            outfit_look_type: 1,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            condition_immunities: vec![],
            defense: Some(0),
            armor: Some(0),
            mitigation: Some(CreatureExactRatio {
                numerator: 0,
                denominator: 1,
            }),
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        }
    }

    /// A Channel with the given creature profiles and one player on each tile.
    pub(in super::super) fn arena(
        creatures: &[(&str, i64)],
        players: &[MovementLocalPosition],
    ) -> Result<(ChannelRuntimeV1, Vec<(ExactActorRef, GameSessionId)>), CarrierError> {
        let (mut runtime, first, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_capacity(1, 48);
        let mut party = vec![(first, session)];
        for tag in 2..=players.len() {
            let mut bytes = *session.as_bytes();
            bytes[15] = u8::try_from(tag).map_err(|_| CarrierError::PlanConflict)?;
            let session = GameSessionId::decode(&bytes).map_err(|_| CarrierError::WrongScope)?;
            let reserved = runtime.reserve_fresh_session(session)?;
            party.push((runtime.commit_fresh_session(reserved)?, session));
        }
        for (&(actor, _), &position) in party.iter().zip(players) {
            runtime.initialize_pinned_test_position(actor, position)?;
        }
        let table = CompiledCreaturePolicies::from_active_artifact(
            runtime.content_pin().server_artifact_digest(),
            creatures
                .iter()
                .map(|&(key, health)| policy(key, health))
                .collect(),
        )
        .map_err(|_| CarrierError::PlanConflict)?;
        runtime.install_companion_policies(table)?;
        Ok((runtime, party))
    }

    pub(in super::super) fn spawn(
        runtime: &mut ChannelRuntimeV1,
        creature: &str,
        at: MovementLocalPosition,
    ) -> Result<ExactActorRef, CarrierError> {
        let health = runtime.companion_policy(creature)?.maximum_health;
        runtime
            .commit_quest_creature_spawn(&[(creature, health, at)])?
            .first()
            .copied()
            .ok_or(CarrierError::PlanConflict)
    }

    /// Damage through the owner damage path, so the fight's damage rule applies.
    pub(in super::super) fn damage(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        amount: i64,
        tag: u32,
    ) -> Result<(), CarrierError> {
        let key = runtime
            .companion_snapshot(actor)?
            .state
            .policy
            .definition_key
            .to_string();
        let occurrence = format!("test-hit-{tag}");
        let binding = format!("{occurrence}\0test");
        runtime
            .borrow_exact_actor_commit_at_us(1)
            .commit_raw_creature_damage_batch(
                &[actor],
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: occurrence.as_bytes(),
                    binding: binding.as_bytes(),
                    damage: amount,
                },
                |_| Ok(()),
            )
    }

    pub(in super::super) fn health(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> i64 {
        runtime
            .companion_snapshot(actor)
            .map_or(0, |snapshot| snapshot.health)
    }

    pub(in super::super) fn is(
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        creature: &str,
    ) -> bool {
        runtime.matches_live_creature_identity(actor, creature.as_bytes())
    }

    pub(in super::super) fn walk(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        to: MovementLocalPosition,
    ) -> Result<(), CarrierError> {
        let mut movement = runtime.borrow_movement_position();
        let before = movement.read(actor)?;
        movement.commit_creature_relocation(actor, before, to)?;
        Ok(())
    }

    /// Move a player one tile at a time.
    pub(in super::super) fn walk_player(
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        to: MovementLocalPosition,
    ) -> Result<(), CarrierError> {
        let mut movement = runtime.borrow_movement_position();
        let mut here = movement.read(actor)?;
        while here.position() != to {
            let from = here.position();
            let next = MovementLocalPosition {
                x: from.x + (to.x - from.x).signum(),
                y: from.y + (to.y - from.y).signum(),
                floor: from.floor,
            };
            here = movement.commit_adjacent(here, next)?;
        }
        Ok(())
    }

    /// The room a test fight sees; players leave `dead` to simulate a wipe.
    #[derive(Default)]
    pub(in super::super) struct Room {
        pub dead: RefCell<Vec<ExactActorRef>>,
        pub ejected: RefCell<Vec<(ExactActorRef, MovementLocalPosition)>>,
        pub mirrors: RefCell<BTreeMap<(u16, u16), u16>>,
        pub vocations: RefCell<BTreeMap<[u8; 16], &'static str>>,
    }

    impl Room {
        pub(in super::super) fn run<R>(&self, run: impl FnOnce(&Stage<'_>) -> R) -> R {
            let inside = |p: MovementLocalPosition| {
                p.floor == 13 && (100..=130).contains(&p.x) && (100..=130).contains(&p.y)
            };
            let dead = |actor| self.dead.borrow().contains(&actor);
            let walkable = |_: &ChannelRuntimeV1, _: MovementLocalPosition| true;
            let eject = |runtime: &mut ChannelRuntimeV1,
                         players: Vec<Player>,
                         to: MovementLocalPosition|
             -> Result<(), CarrierError> {
                for player in &players {
                    walk_player(runtime, player.0, to)?;
                }
                self.ejected
                    .borrow_mut()
                    .extend(players.iter().map(|player| (player.0, to)));
                Ok(())
            };
            let mirror = |p: Position, ids: [u16; 4]| {
                self.mirrors
                    .borrow()
                    .get(&(p.x, p.y))
                    .copied()
                    .filter(|id| ids.contains(id))
            };
            let vocation = |_: &ChannelRuntimeV1, actor: ExactActorRef, _: GameSessionId| {
                self.vocations
                    .borrow()
                    .get(&actor.placement_identity())
                    .copied()
            };
            run(&Stage {
                inside: &inside,
                dead: &dead,
                walkable: &walkable,
                eject: &eject,
                mirror: &mirror,
                vocation: &vocation,
            })
        }
    }
}
