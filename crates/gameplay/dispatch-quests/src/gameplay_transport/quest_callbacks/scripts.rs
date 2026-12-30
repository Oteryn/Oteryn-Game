//! Runs the `quest_script` rows: conditions with their own refusal, timed locks and delayed steps.
//!
//! Locks and waiting steps are Channel memory. A restart drops both, and the map comes back as its
//! file shows it, so a change that a later step would have undone is gone as well. Nothing that a
//! player keeps waits here except a due credit, which is tried again while the Channel runs.

use crate::content::{LogicalCell, QualifiedNativeEntryRoom};
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId};
use crate::foundation::{CommandId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::gameplay_transport::quest_callbacks::script_actors::{
    chosen, facing, first_health, heal_creature, move_creature, roll, send_back,
};
use crate::gameplay_transport::quest_callbacks::script_players::{carried_keys, held};
use crate::gameplay_transport::quest_callbacks::step_command;
use crate::map::boot::BundleMap;
use crate::map::facts::TimedSwapTile;
use crate::map::view::MapFacts;
use oteryn_gameplay_combat_rules::dispatch_target::in_protection_zone as in_protection_zone_rule;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::connection::{UseCommand, UseOutcome};
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::boss_room::{
    ChargeSource, KillCharge,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::tile_entries;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_actors::creature_event;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::script_debts::{
    Debt, Owed,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::scripts::{
    Running, Scripts, Turn, lock_key,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{local, native, tile};
use oteryn_gameplay_quests::quest::quest_scripts;
use oteryn_gameplay_quests::quest::quest_scripts::Otherwise;
use oteryn_gameplay_quests::quest::quest_scripts::{
    Action, Area, Check, Condition, Killers, Script,
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::interned;
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent};
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::collections::BTreeMap;
use std::sync::Arc;

/// What the conditions look at.
pub struct Look<'a> {
    pub map: &'a BundleMap,
    pub runtime: &'a ChannelRuntimeV1,
    pub states: &'a ChannelSpellStates,
    pub scripts: &'a Scripts,
    pub track: &'a dyn Fn(&str) -> Option<i64>,
    pub clock_s: Option<i64>,
    pub now_us: u64,
    pub waits: &'a BossWaits,
    /// What the player wears now, when it is known.
    pub worn: &'a dyn Fn() -> Option<Arc<[String]>>,
    pub room: Option<&'a QualifiedNativeEntryRoom>,
}

/// The seconds until the player may fight a boss again. A boss that could not be read is absent.
pub type BossWaits = BTreeMap<&'static str, u64>;

pub fn place_of(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Option<Position> {
    let at = native(runtime.read_actor_position(actor).ok()?.position())?;
    Some(Position {
        x: at.x,
        y: at.y,
        floor: at.floor,
    })
}

/// The players and creatures in the area. A player has a session.
pub fn inside(
    runtime: &ChannelRuntimeV1,
    area: &Area,
) -> Vec<(ExactActorRef, Position, Option<GameSessionId>)> {
    let (across, down) = (area.to.x - area.from.x, area.to.y - area.from.y);
    let centre = local(Position {
        x: area.from.x + across / 2,
        y: area.from.y + down / 2,
        floor: area.from.floor,
    });
    runtime
        .positioned_actors_near(centre, across.max(down).div_ceil(2))
        .map(|rows| {
            rows.iter()
                .filter_map(|(actor, snapshot, session)| {
                    let at = native(snapshot.position())?;
                    let at = Position {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                    };
                    area.contains(at).then_some((*actor, at, *session))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The living players that an action reaches: those in the area, or the one of the script.
pub fn reached(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    turn: &Turn,
    area: Option<&Area>,
) -> Vec<(ExactActorRef, GameSessionId)> {
    let mut players: Vec<_> = match area {
        Some(area) => inside(runtime, area)
            .into_iter()
            .filter_map(|(actor, _, session)| Some((actor, session?)))
            .collect(),
        None => turn
            .session
            .map(|session| (turn.actor, session))
            .into_iter()
            .collect(),
    };
    players.retain(|(actor, session)| {
        !states.is_dead(*actor) && runtime.player_control_facts(*actor, *session).is_ok()
    });
    players
}

/// The living creatures of these kinds in the area, with their keys.
pub fn creatures_inside(
    runtime: &ChannelRuntimeV1,
    kinds: &[String],
    area: &Area,
) -> Vec<(ExactActorRef, Position, String)> {
    inside(runtime, area)
        .into_iter()
        .filter(|(_, _, session)| session.is_none())
        .filter_map(|(actor, at, _)| {
            let key = runtime.current_live_creature_identity(actor).ok()?;
            let key = std::str::from_utf8(key).ok()?;
            (kinds.is_empty() || kinds.iter().any(|kind| kind == key))
                .then(|| (actor, at, key.to_owned()))
        })
        .collect()
}

pub fn shows(map: &BundleMap, position: Position, appearance: u16) -> bool {
    tile_entries(map, local(position)).is_some_and(|tile| {
        tile.entries
            .iter()
            .any(|(_, entry)| entry.appearance_id == appearance)
    })
}

pub fn between<T: PartialOrd>(value: T, minimum: Option<T>, maximum: Option<T>) -> bool {
    minimum.is_none_or(|minimum| value >= minimum) && maximum.is_none_or(|maximum| value <= maximum)
}

pub fn spawn_on_entry(
    runtime: &mut ChannelRuntimeV1,
    turn: &Turn,
    creature: &str,
) -> Option<ExactActorRef> {
    let health = runtime.companion_policy(creature).ok()?.maximum_health;
    runtime
        .commit_quest_creature_spawn(&[(creature, health, local(turn.at))])
        .ok()?
        .pop()
}

/// Whether the time in this track is so many seconds old.
pub fn elapsed(stored: i64, after_s: u32, clock_s: i64) -> bool {
    stored <= 0 || clock_s >= stored.saturating_add(i64::from(after_s))
}

/// Nothing when the value cannot be read now. Then the condition fails, also with `not`.
pub fn check(look: &Look<'_>, turn: &Turn, check: &Check) -> Option<bool> {
    Some(match check {
        Check::Track {
            track,
            minimum,
            maximum,
        } => between((look.track)(track)?, *minimum, *maximum),
        Check::Timer { track, after_s } => elapsed((look.track)(track)?, *after_s, look.clock_s?),
        Check::Level { minimum, maximum } => {
            let state = look.states.get(look.runtime, turn.actor, turn.session?)?;
            between(state.character_facts().level, *minimum, *maximum)
        }
        Check::Inside(area) => area.contains(place_of(look.runtime, turn.actor)?),
        Check::TargetInside(area) => turn
            .target
            .is_some_and(|target| area.contains(place_of(look.runtime, target).unwrap_or(turn.at))),
        Check::CreatureHealth {
            creatures,
            area,
            minimum,
            maximum,
        } => first_health(look.runtime, creatures, area)
            .is_some_and(|health| between(health, minimum.map(u64::from), maximum.map(u64::from))),
        Check::Carries { items } => {
            let carried = turn.carried.as_deref()?;
            items.iter().any(|item| carried.contains(item))
        }
        Check::Wears { items } => (look.worn)()?.iter().any(|item| items.contains(item)),
        Check::ProtectionZone {} => {
            let at = look
                .runtime
                .read_actor_position(turn.actor)
                .ok()?
                .position();
            in_protection_zone_rule(
                look.room?,
                LogicalCell {
                    x: at.x,
                    y: at.y,
                    z: i32::from(at.floor),
                },
            )?
        }
        Check::ZoneLocked {} => {
            oteryn_gameplay_dispatch_core::gameplay_transport::pvp_live::locks::pz_blocked(
                look.states,
                turn.actor,
                turn.session?,
                SemanticTimeMicros::from_micros(look.now_us),
            )
        }
        Check::Premium {} => turn.premium?,
        Check::Vocation { any_of } => {
            let state = look.states.get(look.runtime, turn.actor, turn.session?)?;
            let vocation = state.character_facts().vocation;
            any_of
                .iter()
                .any(|key| crate::spell::Vocation::from_key(key) == Some(vocation))
        }
        Check::KnowsSpell { any_of } => {
            let state = look.states.get(look.runtime, turn.actor, turn.session?)?;
            any_of
                .iter()
                .any(|key| state.learned_spells().contains(key))
        }
        Check::Object {
            position,
            appearance,
        } => shows(look.map, position.unwrap_or(turn.at), *appearance),
        Check::Creatures {
            creatures,
            area,
            at_least,
        } => creatures_inside(look.runtime, creatures, area).len() >= usize::from(*at_least),
        Check::Players { area, at_least } => {
            reached(look.runtime, look.states, turn, Some(area)).len() >= usize::from(*at_least)
        }
        Check::Unlocked { lock, scope } => !look
            .scripts
            .is_locked(&lock_key(lock, *scope, turn), look.now_us),
        Check::Roll { from, to, of, die } => {
            (*from..=*to).contains(&roll(look.runtime, turn, (*die, *of))?)
        }
        Check::Facing(way) => facing(look.runtime, turn.actor)? == *way,
        Check::Outfit { looks } => look
            .states
            .get(look.runtime, turn.actor, turn.session?)?
            .owned_conditions()
            .outfit_at(look.now_us)
            .is_some_and(|worn| looks.contains(&worn)),
        Check::BossReady { boss, .. } => *look.waits.get(boss.as_str())? == 0,
        Check::Any(checks) => {
            let answers: Vec<_> = checks
                .iter()
                .map(|one| {
                    crate::gameplay_transport::quest_callbacks::scripts::check(look, turn, one)
                })
                .collect();
            if !answers.contains(&Some(true)) && answers.contains(&None) {
                return None;
            }
            answers.contains(&Some(true))
        }
    })
}

/// The first condition that does not hold.
pub fn failing<'a>(
    look: &Look<'_>,
    turn: &Turn,
    conditions: &'a [Condition],
) -> Option<&'a Condition> {
    conditions
        .iter()
        .find(|condition| check(look, turn, &condition.check).is_none_or(|on| on == condition.not))
}

/// At least one point, so that the hit is felt at any level.
pub fn part_of(maximum: u32, percent: u8) -> u32 {
    let part = u64::from(maximum) * u64::from(percent) / 100;
    u32::try_from(part).unwrap_or(u32::MAX).max(1)
}

/// The tiles of an action; none written means the tile of the trigger.
pub fn tiles<'a>(positions: &'a [Position], turn: &'a Turn) -> &'a [Position] {
    if positions.is_empty() {
        std::slice::from_ref(&turn.at)
    } else {
        positions
    }
}

pub fn transform(map: &BundleMap, position: Position, from: u16, to: u16) -> bool {
    let found = tile_entries(map, local(position)).and_then(|tile| {
        tile.entries
            .into_iter()
            .find(|(_, entry)| entry.appearance_id == from)
    });
    let Some((key, _)) = found else { return false };
    if key >> 62 == 2 {
        return map
            .facts
            .compare_transform_movement_item(key, map.facts.object_revision(key), to);
    }
    map.facts
        .quest_callback_replacement(key, to)
        .is_some_and(|after| {
            map.facts.apply_quest_callback(
                key,
                map.facts.object_revision(key),
                after,
                &[],
                &[],
                false,
                None,
            )
        })
}

pub fn remove(map: &BundleMap, position: Position, appearance: u16) {
    let entries = tile_entries(map, local(position)).map(|tile| tile.entries);
    for (depth, (key, entry)) in entries.unwrap_or_default().into_iter().enumerate() {
        if entry.appearance_id != appearance {
            continue;
        }
        if key >> 62 == 2 {
            map.facts
                .remove_movement_item(tile(position), key, appearance);
        } else if depth != 0 {
            // An object of the map file is hidden until a restart. The ground always stays.
            map.facts.apply_quest_callback(
                key,
                map.facts.object_revision(key),
                entry,
                &[key],
                &[],
                false,
                None,
            );
        }
    }
}

/// A player and the keys of what the player wears, when that is known.
pub type Paid = (ExactActorRef, GameSessionId, Option<Arc<[String]>>);

pub type Guards<'a, 'b> = (&'a mut ChannelRuntimeV1, &'b mut ChannelSpellStates);

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// The value that the player's current copy shows. The row itself reads the stored one again.
    pub fn shown_track(&self, session: GameSessionId, track: &str) -> Option<i64> {
        let sessions = self.states.quest_sessions.lock().ok()?;
        let copy = sessions.get(&session)?.copy.as_ref()?;
        copy.tracks().get(track).copied().or_else(|| {
            self.quest_catalogue
                .as_ref()?
                .track(track)
                .map(|track| track.initial)
        })
    }

    pub fn start_script(
        &self,
        guards: Guards<'_, '_>,
        map: &BundleMap,
        script: &'static Script,
        turn: Turn,
    ) {
        let start_us = self.owner_now().get();
        self.play(
            guards,
            map,
            Running {
                script,
                turn,
                step: 0,
                start_us,
                due_us: start_us,
            },
        );
    }

    /// The players of one payment, each with what the player wore at the death, or wears now.
    pub fn paid(
        &self,
        (runtime, states): (&ChannelRuntimeV1, &ChannelSpellStates),
        turn: &Turn,
        killers: Option<Killers>,
        area: Option<&Area>,
    ) -> Vec<Paid> {
        let Some(who) = killers else {
            return reached(runtime, states, turn, area)
                .into_iter()
                .map(|(actor, session)| (actor, session, self.worn_now(session)))
                .collect();
        };
        // A killer who died in the same fight counts as well.
        turn.killers
            .iter()
            .filter(|killer| match who {
                Killers::All => killer.hurt,
                Killers::Top => killer.top,
                Killers::TopParty => killer.top || killer.party,
            })
            .map(|killer| (killer.actor, killer.session, killer.worn.clone()))
            .collect()
    }

    pub fn act(
        &self,
        (runtime, states): Guards<'_, '_>,
        map: &BundleMap,
        turn: &Turn,
        action: &'static Action,
        place: (usize, usize),
        due_us: u64,
    ) {
        let now = self.owner_now().get();
        match action {
            Action::Effect {
                effect,
                positions,
                on_player,
            } => {
                let player = on_player.then(|| place_of(runtime, turn.actor)).flatten();
                let written: &[Position] = if *on_player && positions.is_empty() {
                    &[]
                } else {
                    tiles(positions, turn)
                };
                for at in written.iter().chain(&player) {
                    map.facts.emit_movement_effect(tile(*at), *effect);
                }
            }
            Action::Message { text, area } => {
                for (_, session) in reached(runtime, states, turn, area.as_ref()) {
                    self.states.chat.push_quest_feedback(session, text);
                }
            }
            Action::Say { text, position } => {
                map.facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: turn.actor,
                        position: tile(position.unwrap_or(turn.at)),
                        talk_type: 36,
                        text: text.clone(),
                        captured_name: None,
                    });
            }
            Action::Transform {
                positions,
                from,
                to,
            } => {
                for at in tiles(positions, turn) {
                    transform(map, *at, *from, *to);
                }
            }
            Action::Place {
                positions,
                appearance,
                for_ms,
            } => {
                for at in tiles(positions, turn) {
                    if let Some(for_ms) = for_ms {
                        let until = now.saturating_add(u64::from(*for_ms) * 1_000);
                        map.facts
                            .create_timed_movement_item(tile(*at), *appearance, until);
                    } else {
                        map.facts.place_movement_item(tile(*at), *appearance);
                    }
                }
            }
            Action::Remove {
                positions,
                appearance,
            } => {
                for at in tiles(positions, turn) {
                    remove(map, *at, *appearance);
                }
            }
            Action::Spawn {
                creature,
                positions,
            } => {
                for at in tiles(positions, turn) {
                    self.spawn_quest_creatures(runtime, local(*at), &[creature]);
                }
            }
            Action::RemoveCreatures {
                creatures,
                area,
                limit,
                percent,
                effect,
            } => {
                let limit = limit.map_or(usize::MAX, usize::from);
                let content = runtime.content_pin().server_artifact_digest();
                let Ok(stamp) = runtime.issue_owner_work() else {
                    return;
                };
                for (actor, at, key) in creatures_inside(runtime, creatures, area)
                    .into_iter()
                    .filter(|(actor, _, _)| {
                        percent.is_none_or(|percent| chosen(runtime, turn, *actor, percent))
                    })
                    .take(limit)
                    .collect::<Vec<_>>()
                {
                    let removed = runtime
                        .remove_current_native_encounter_subject(stamp, actor, &key, content)
                        .is_ok();
                    if removed && let Some(effect) = effect {
                        map.facts.emit_movement_effect(tile(at), *effect);
                    }
                }
            }
            Action::Harm { harm, area } => {
                let (step, number) = place;
                let mut occurrence = turn.id.get().to_be_bytes().to_vec();
                occurrence.extend_from_slice(&step.to_be_bytes());
                occurrence.extend_from_slice(&number.to_be_bytes());
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let at = place_of(runtime, player.0);
                    let struck = oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::hurt(states, runtime, player, harm, &occurrence, now);
                    if let (true, Some(effect), Some(at)) = (struck, harm.effect, at) {
                        map.facts.emit_movement_effect(tile(at), effect);
                    }
                }
            }
            Action::HarmPercent {
                element,
                percent,
                effect,
                area,
            } => {
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let Some(maximum) = states
                        .get(runtime, player.0, player.1)
                        .map(|state| state.character_facts().max_health)
                    else {
                        continue;
                    };
                    let at = place_of(runtime, player.0);
                    let damage = part_of(maximum, *percent);
                    let struck = oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::take_life(states, runtime, player, *element, damage, now);
                    if let (true, Some(effect), Some(at)) = (struck, *effect, at) {
                        map.facts.emit_movement_effect(tile(at), effect);
                    }
                }
            }
            Action::Wave(wave) => {
                self.strike_before((&*runtime, &mut *states), map, (turn, place), wave);
            }
            Action::Lock {
                lock,
                scope,
                for_ms,
            } => {
                // From the time of the step, so that a later step of this script which waits as
                // long finds the lock open.
                if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
                    scripts.lock(lock_key(lock, *scope, turn), *for_ms, due_us);
                }
            }
            Action::Credit {
                callback,
                dice,
                area,
                behind,
                killers,
                wearing,
            } => {
                let draws: Option<Vec<u16>> = (1..)
                    .zip(dice)
                    .map(|(die, of)| roll(runtime, turn, (die, *of)))
                    .collect();
                let Some(callback) = draws.map(|draws| quest_scripts::chosen_row(callback, &draws))
                else {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                        "event=quest_script_credit_lost reason=draw",
                    );
                    return;
                };
                let left = turn
                    .from
                    .filter(|_| *behind)
                    .map(|at| Area { from: at, to: at });
                let players = self.paid(
                    (&*runtime, &*states),
                    turn,
                    *killers,
                    left.as_ref().or(area.as_ref()),
                );
                let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() else {
                    return;
                };
                for (actor, session, worn) in players {
                    let wears = worn
                        .as_ref()
                        .map(|worn| worn.iter().any(|item| wearing.contains(item)));
                    if !wearing.is_empty() && wears == Some(false) {
                        continue;
                    }
                    scripts.debts.owe(Owed {
                        debt: Debt::Credit {
                            callback: callback.clone(),
                            // Only what was not known is asked again at the payment.
                            wearing: if wears.is_some() {
                                &[]
                            } else {
                                wearing.as_slice()
                            },
                        },
                        actor,
                        session,
                        command: turn.command_for(session),
                        due_us: now,
                    });
                }
                states.owner_wake.notify_one();
            }
            Action::Cooldown {
                boss,
                creature,
                for_s,
                area,
                killers,
            } => {
                // The ledger of the bosses that died: the player's own turn writes it, and a
                // player who leaves does not leave before that.
                for (_, session, _) in
                    self.paid((&*runtime, &*states), turn, *killers, area.as_ref())
                {
                    states.encounter_phases.keep_kill_charge(KillCharge {
                        session,
                        boss: interned(boss),
                        creature: interned(creature),
                        cooldown_s: *for_s,
                        replaces: true,
                        source: ChargeSource::Script(turn.id),
                    });
                }
                states.owner_wake.notify_one();
            }
            Action::ExchangeWorn {
                from,
                to,
                area,
                killers,
            } => {
                for (actor, session, worn) in
                    self.paid((&*runtime, &*states), turn, *killers, area.as_ref())
                {
                    if worn.is_some_and(|worn| !worn.contains(from)) {
                        continue;
                    }
                    self.owe_items(turn, (actor, session), Debt::Exchange(from, to), place);
                }
                states.owner_wake.notify_one();
            }
            Action::DropWorn { items } => {
                for player in reached(runtime, states, turn, None) {
                    self.owe_items(turn, player, Debt::Drop(items), place);
                }
                states.owner_wake.notify_one();
            }
            Action::Move { to, area, effect } => {
                for player in reached(runtime, states, turn, area.as_ref()) {
                    let target = place_of(runtime, player.0).and_then(|at| to.resolve(at));
                    let Some(target) = target else { continue };
                    if self.move_player((&mut *runtime, &mut *states), map, player, target)
                        && let Some(effect) = effect
                    {
                        map.facts.emit_movement_effect(tile(target), *effect);
                    }
                }
            }
            Action::SendBack { effect } => {
                if let Some(from) = turn.from
                    && send_back(runtime, turn, from)
                    && let Some(effect) = effect
                {
                    map.facts.emit_movement_effect(tile(from), *effect);
                }
            }
            Action::Become {
                creatures,
                area,
                to,
                health,
                effect,
            } => {
                for (actor, at, _) in creatures_inside(runtime, creatures, area) {
                    match self.change_creature(runtime, (actor, to), *health, now) {
                        Ok(()) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                &format!("event=quest_script_form_refused reason={error:?}"),
                            )
                        }
                    }
                }
            }
            Action::MoveCreatures {
                creatures,
                area,
                to,
                health_of,
                effect,
            } => {
                let health = health_of.as_ref().and_then(|other| {
                    let (model, _, _) = creatures_inside(runtime, &other.creatures, &other.area)
                        .into_iter()
                        .next()?;
                    runtime.live_creature_health(model)
                });
                for (actor, _, _) in creatures_inside(runtime, creatures, area) {
                    match move_creature(runtime, actor, *to, health, now) {
                        Ok(at) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                &format!("event=quest_script_move_refused reason={error:?}"),
                            )
                        }
                    }
                }
            }
            Action::RemoveTarget { effect } => {
                let Some(target) = turn.target else { return };
                let at = place_of(runtime, target);
                let content = runtime.content_pin().server_artifact_digest();
                let key = runtime
                    .current_live_creature_identity(target)
                    .ok()
                    .and_then(|key| std::str::from_utf8(key).ok())
                    .map(str::to_owned);
                let (Some(key), Ok(stamp)) = (key, runtime.issue_owner_work()) else {
                    return;
                };
                let removed = runtime
                    .remove_current_native_encounter_subject(stamp, target, &key, content)
                    .is_ok();
                if let (true, Some(effect), Some(at)) = (removed, effect, at) {
                    map.facts.emit_movement_effect(tile(at), *effect);
                }
            }
            Action::HealCreatures {
                creatures,
                area,
                amount,
                effect,
            } => {
                for (actor, at, _) in creatures_inside(runtime, creatures, area) {
                    match heal_creature(runtime, actor, *amount, now) {
                        Ok(()) => {
                            if let Some(effect) = effect {
                                map.facts.emit_movement_effect(tile(at), *effect);
                            }
                        }
                        Err(error) => {
                            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                                &format!("event=quest_script_heal_refused reason={error:?}"),
                            )
                        }
                    }
                }
            }
            Action::FeignDeath {
                male,
                female,
                for_ms,
            } => {
                for player in reached(runtime, states, turn, None) {
                    let body = if self.states.chat.female_npc_speaker(player.1) {
                        *female
                    } else {
                        *male
                    };
                    self.feign_death((&mut *runtime, &mut *states), map, player, (body, *for_ms));
                }
            }
            Action::Disguise { look, for_ms } => {
                for player in reached(runtime, states, turn, None) {
                    self.disguise((&*runtime, &mut *states), player, Some((*look, *for_ms)));
                }
            }
            Action::Undisguise {} => {
                for player in reached(runtime, states, turn, None) {
                    self.disguise((&*runtime, &mut *states), player, None);
                }
            }
            Action::Swap {
                swap,
                for_ms,
                stacks,
                lines,
            } => {
                let Some(session) = turn.session else { return };
                let shown = lines
                    .iter()
                    .flat_map(|line| line.tiles(stacks))
                    .map(|(position, stack)| TimedSwapTile {
                        position: tile(position),
                        items: &stack.items,
                        blocked: stack.blocked,
                    })
                    .collect::<Vec<_>>();
                let until = now.saturating_add(u64::from(*for_ms) * 1_000);
                let owner = (turn.actor, session);
                if map
                    .facts
                    .open_timed_swap(map.overlay.base(), swap, owner, until, &shown)
                {
                    states.owner_wake.notify_one();
                } else {
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(&format!(
                        "event=timed_swap_refused swap={swap}"
                    ));
                }
            }
        }
    }

    /// A write of worn items. The same action of the same trigger always gives the same command.
    pub fn owe_items(
        &self,
        turn: &Turn,
        (actor, session): (ExactActorRef, GameSessionId),
        debt: Debt,
        (step, action): (usize, usize),
    ) {
        let part = format!("items/{step}/{action}/{debt:?}");
        let kept = creature_event(actor, part.as_bytes(), turn.id.get()).is_some_and(|id| {
            self.states
                .quest_callbacks
                .scripts
                .lock()
                .is_ok_and(|mut scripts| {
                    scripts.debts.owe(Owed {
                        debt,
                        actor,
                        session,
                        command: CommandRef::new(session, id),
                        due_us: self.owner_now().get(),
                    });
                    true
                })
        });
        if !kept {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=quest_script_items_lost reason=command",
            );
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Asked before the callback row runs. The conditions only choose the refusal: the row keeps
    /// its own storage guards, which its transaction reads again.
    pub async fn scripts_admit(&self, callback: &str, turn: &Turn) -> bool {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return true;
        }
        let Some(map) = self.bundle_map() else {
            return false;
        };
        let waits = self.boss_waits(turn, scripts).await;
        let turn = &self.with_carried(turn.clone(), scripts).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let known = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|registry| registry.knows(callback, turn));
        if known {
            return true;
        }
        if !scripts
            .iter()
            .all(|script| self.admits(map, (&mut runtime, &mut states), turn, script, &waits))
        {
            return false;
        }
        let now = self.owner_now().get();
        self.states
            .quest_callbacks
            .scripts
            .lock()
            .map(|mut registry| registry.pass(callback, turn, scripts.iter().copied(), now))
            .is_ok()
    }

    pub(super) async fn settle_recovered_scripts(
        &self,
        callback: &str,
        cause: crate::durability::quest_state::QuestCause,
        result: UseDisposition,
    ) {
        use crate::durability::quest_state::QuestCause;
        let (QuestCause::Use(command) | QuestCause::Step(command)) = cause else {
            return;
        };
        let turn = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .ok()
            .and_then(|registry| {
                registry
                    .passed
                    .get(&command.game_session_id())
                    .filter(|passed| passed.command == command && passed.callback == callback)
                    .map(|passed| passed.turn.clone())
            });
        if let Some(turn) = turn {
            Box::pin(self.settle_scripts(callback, &turn, result)).await;
        }
    }

    /// As [`Self::settle_recovered_scripts`], for a recovery that may still not know the result.
    /// Its callback is retained then, and so are the locks and the turn of its script.
    pub async fn settle_recovered_step(
        &self,
        callback: &str,
        cause: crate::durability::quest_state::QuestCause,
        result: UseDisposition,
    ) {
        use crate::durability::quest_state::QuestCause;
        if result != UseDisposition::Committed
            && let QuestCause::Use(command) | QuestCause::Step(command) = cause
            && false && self.retains_callback(callback, command)
        {
            return;
        }
        Box::pin(self.settle_recovered_scripts(callback, cause, result)).await;
    }

    /// Whether the callback of `command` waits for its recovery.
    fn retains_callback(&self, callback: &str, command: CommandRef) -> bool {
        use crate::durability::quest_state::QuestCause;
        self.states
            .quest_callbacks
            .records
            .lock()
            .map_or(true, |records| {
                records
                    .get(&command.game_session_id())
                    .is_some_and(|pending| {
                        pending.callback == callback
                            && matches!(
                                pending.cause,
                                QuestCause::Use(source) | QuestCause::Step(source)
                                    if source == command
                            )
                    })
            })
    }

    pub(super) async fn settle_active_scripts(
        &self,
        callback: &str,
        turn: &Turn,
        result: UseDisposition,
    ) {
        // A retained callback may already have committed. Its recovery settles the original turn.
        if result != UseDisposition::Committed
            && turn
                .command()
                .is_some_and(|command| self.retains_callback(callback, command))
        {
            return;
        }
        Box::pin(self.settle_scripts(callback, turn, result)).await;
    }

    /// Called with the result of the row that [`Self::scripts_admit`] let go on.
    pub async fn settle_scripts(&self, callback: &str, turn: &Turn, result: UseDisposition) {
        let scripts = quest_scripts::of_callback(callback);
        if scripts.is_empty() {
            return;
        }
        let registry = &self.states.quest_callbacks.scripts;
        match result {
            UseDisposition::Committed => {}
            // The row may still commit when the client repeats the command.
            UseDisposition::StaleState => return,
            _ => {
                if let Ok(mut registry) = registry.lock() {
                    registry.fail(callback, turn);
                }
                return;
            }
        }
        if registry
            .lock()
            .map_or(true, |registry| registry.has_run(callback, turn))
        {
            return;
        }
        let Some(map) = self.bundle_map() else {
            return;
        };
        let carried = self.with_carried(turn.clone(), scripts).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        // From here nothing waits: a caller that gives up before has run nothing.
        if !registry
            .lock()
            .is_ok_and(|mut registry| registry.first_run(callback, turn))
        {
            return;
        }
        for script in scripts {
            self.start_script((&mut runtime, &mut states), map, script, carried.clone());
        }
    }

    /// Every step that no callback row owns. Answers where the player stands then.
    pub async fn step_scripts(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        origin: MovementPositionSnapshot,
        entered: MovementPositionSnapshot,
    ) -> MovementPositionSnapshot {
        if origin.position() == entered.position() {
            return entered;
        }
        let Some(at) = native(entered.position()) else {
            return entered;
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let scripts = quest_scripts::at_step(at);
        if scripts.is_empty() {
            return entered;
        }
        let (Some(map), Some(command)) = (
            self.bundle_map(),
            step_command(actor, session, entered.revision(), self.reset_epoch),
        ) else {
            return entered;
        };
        // Chosen before the first one runs: a script that turns the tile to its next form must
        // not start the script of that form in the same step.
        let chosen: Vec<&'static Script> = scripts
            .iter()
            .filter(|(step, _)| step.appearance.is_none_or(|shown| shows(map, at, shown)))
            .map(|(_, script)| *script)
            .collect();
        if chosen.is_empty() {
            return entered;
        }
        let turn = Turn::of_player(actor, command, at);
        let waits = self.boss_waits(&turn, &chosen).await;
        let turn = self.with_carried(turn, &chosen).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        for script in chosen {
            // A script that took the player away ends the others of this tile.
            if states.is_dead(actor) || runtime.read_actor_position(actor) != Ok(entered) {
                break;
            }
            if !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits) {
                continue;
            }
            // The player's current position proves the landing. A nearest-free
            // search would always move the ambush off the occupied tile.
            if let quest_scripts::On::Step(step) = &script.on
                && let Some(key) = &step.spawn
                && (!self.prepare_quest_spawn(&mut runtime)
                    || spawn_on_entry(&mut runtime, &turn, key).is_none())
            {
                continue;
            }
            self.start_script((&mut runtime, &mut states), map, script, turn.clone());
        }
        runtime.read_actor_position(actor).unwrap_or(entered)
    }

    /// An item used on an object that has no callback row for it. The first script that knows the
    /// item and the object answers.
    pub async fn use_tool_script(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        intent: &UseIntent,
        source: Option<[u8; 16]>,
        key: u64,
    ) -> Option<UseOutcome> {
        if quest_scripts::of_tools().is_empty() {
            return None;
        }
        let map = self.bundle_map()?;
        let at = match map.facts.movement_item(key) {
            Some((at, _)) => at,
            None => crate::map::view::placement_of(key)?.0,
        };
        let at = Position {
            x: at.x,
            y: at.y,
            floor: at.floor,
        };
        let shown = tile_entries(map, local(at))?
            .entries
            .into_iter()
            .find(|(entry, _)| *entry == key)?
            .1
            .appearance_id;
        if !quest_scripts::of_tools()
            .iter()
            .any(|(tool, _)| tool.answers(at, shown))
        {
            return None;
        }
        let inventory = self.use_inventory(command.item_fence?).await.ok()?;
        let index = self
            .active_generation
            .and_then(crate::content::ActiveGeneration::native_gameplay)
            .and_then(|native| native.item_index());
        let script = held(&inventory)
            .filter(|item| {
                let definition = index.and_then(|index| {
                    index.definition_ref(
                        &item.definition.family,
                        &item.definition.production_key,
                        &item.definition.revision_ref,
                    )
                });
                crate::gameplay_transport::mount_taming::quest_objects::matches_source(
                    &intent.target,
                    source,
                    item.item_instance_id,
                    definition,
                )
            })
            .find_map(|item| {
                let fluid = inventory.fluids.get(&item.item_instance_id).copied();
                quest_scripts::of_tools().iter().find(|(tool, _)| {
                    tool.takes(&item.definition.production_key, at, shown)
                        && tool.accepts_fluid(fluid)
                })
            })
            .map(|(_, script)| *script)?;
        let session = command.game_session_id;
        let command = CommandRef::new(session, CommandId::new(command.command_id).ok()?);
        let mut turn = Turn::of_player(actor, command, at);
        turn.carried = script.asks_carried().then(|| carried_keys(&inventory));
        let turn = self.with_premium(turn, &[script]).await;
        let waits = self.boss_waits(&turn, &[script]).await;
        let (mut runtime, mut states) = self.lock_callback_guards().await;
        let near = place_of(&runtime, actor).is_some_and(|player| {
            player.floor == at.floor && player.x.abs_diff(at.x) <= 1 && player.y.abs_diff(at.y) <= 1
        });
        if !near
            || states.is_dead(actor)
            || !states.spell_idle(&runtime, actor, session)
            || !self.admits(map, (&mut runtime, &mut states), &turn, script, &waits)
        {
            return Some(UseOutcome::rejected());
        }
        self.start_script((&mut runtime, &mut states), map, script, turn);
        Some(UseOutcome {
            disposition: UseDisposition::Committed,
            ..UseOutcome::rejected()
        })
    }

    /// Called by the source owner cycle, bounded by the waiting scripts and the debts of one pass.
    pub async fn run_due_scripts(&self) {
        self.report_missing_rows();
        self.run_hurt_scripts().await;
        self.run_worn_scripts().await;
        self.run_creature_scripts().await;
        self.run_repeated_scripts().await;
        let now = self.owner_now().get();
        let steps = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|scripts| scripts.has_due(now));
        if steps && let Some(map) = self.bundle_map() {
            let (mut runtime, mut states) = self.lock_callback_guards().await;
            let due = self
                .states
                .quest_callbacks
                .scripts
                .lock()
                .map(|mut scripts| scripts.take_due(now))
                .unwrap_or_default();
            for running in due {
                self.play((&mut runtime, &mut states), map, running);
            }
        }
        self.pay_due_script_debts().await;
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Tells the player why, and answers whether the scripts let the trigger go on.
    pub fn admits(
        &self,
        map: &BundleMap,
        (runtime, states): Guards<'_, '_>,
        turn: &Turn,
        script: &Script,
        waits: &BossWaits,
    ) -> bool {
        let room = self
            .states
            .quest_callbacks
            .scripts
            .lock()
            .is_ok_and(|scripts| scripts.accepts(script));
        if !room {
            oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                "event=quest_script_refused reason=full",
            );
            return false;
        }
        match self
            .host
            .first_failing(map, (&*runtime, &*states), turn, &script.require, waits)
        {
            Ok(()) => true,
            Err(refusal) => {
                if let (Some(refusal), Some(session)) = (refusal, turn.session) {
                    self.refuse((runtime, states), map, (turn, session), refusal, waits);
                }
                false
            }
        }
    }

    /// Runs every step that is due, and keeps the script when a later one waits.
    pub fn play(&self, (runtime, states): Guards<'_, '_>, map: &BundleMap, mut running: Running) {
        let now = self.owner_now().get();
        while let Some(step) = running.script.then.get(running.step) {
            let due_us = running
                .start_us
                .saturating_add(u64::from(step.after_ms) * 1_000);
            let awaiting_credit = running.step > 0
                && step.only_if.iter().any(|condition| {
                    matches!(condition.check, Check::Track { .. } | Check::Timer { .. })
                })
                && running.turn.command().is_some_and(|command| {
                    self.with_script_debts(|debts| {
                        debts.of(command.game_session_id()).any(|(_, open)| {
                            open.owed.command == command
                                && matches!(open.owed.debt, Debt::Credit { .. })
                        })
                    })
                    .unwrap_or(true)
                });
            if due_us > now || awaiting_credit {
                running.due_us = if awaiting_credit {
                    due_us.max(now.saturating_add(1_000_000))
                } else {
                    due_us
                };
                if let Ok(mut scripts) = self.states.quest_callbacks.scripts.lock() {
                    scripts.running.push(running);
                }
                states.owner_wake.notify_one();
                return;
            }
            let holds = self
                .host
                .first_failing(
                    map,
                    (&*runtime, &*states),
                    &running.turn,
                    &step.only_if,
                    &BossWaits::new(),
                )
                .is_ok();
            if holds {
                for (number, action) in step.actions.iter().enumerate() {
                    self.act(
                        (&mut *runtime, &mut *states),
                        map,
                        &running.turn,
                        action,
                        (running.step, number),
                        due_us,
                    );
                }
            } else if step.otherwise == Otherwise::Cancel {
                return;
            }
            running.step += 1;
        }
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn world_seconds(&self) -> Option<i64> {
        let clock = self.host.world_clock_utc_ms();
        i64::try_from(clock? / 1_000).ok()
    }
}
