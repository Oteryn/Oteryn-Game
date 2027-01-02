//! Pinned Vemiath/Chagorz/Bakragore onThink effects on actual native owners.
use super::*;
use oteryn_gameplay_encounters::bosses::rotten_blood::{
    bakragore_think as bak, chagorz_think as chag, vemiath_think as vem,
};
use oteryn_gameplay_entities::carrier::rotten_blood::RottenBloodIconKey;

#[cfg(any(test, feature = "test-support"))]
use crate::gameplay_transport::host::rotten_blood_callbacks::advanced::AgonyCommit;
use crate::gameplay_transport::host::rotten_blood_callbacks::advanced::{
    AdvancedBoss, AdvancedEffect, DueKind, Engine, center,
};

pub mod bak_preparation;
mod effects;
pub mod massive;
mod plan;
mod portals;

#[derive(Debug, Clone)]
struct Player {
    actor: ExactActorRef,
    session: GameSessionId,
    id: u64,
    position: RoomPosition,
    max_health: u32,
    taint: u8,
}
fn source_room(
    key: &str,
) -> Option<crate::content::bosses::activity_template::PinnedActivitySourceRoom> {
    use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Room;
    match key {
        vem::VEMIATH_KEY => Some(Room::Vemiath),
        chag::CHAGORZ_KEY => Some(Room::Chagorz),
        bak::BAKRAGORE_KEY => Some(Room::Bakragore),
        _ => None,
    }
}
#[allow(
    clippy::too_many_arguments,
    reason = "due-only work retains the same separately fenced physical owners"
)]
pub(super) async fn drive_due_through(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    notices: &ServerMessageHub,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    eligible_through_us: u64,
    now: u64,
) -> Result<(), ()> {
    if let Some((due, kind)) = states
        .rotten_blood_callbacks
        .advanced
        .next_source_due(runtime)?
        .filter(|(due, _)| *due <= eligible_through_us && *due <= now)
    {
        match kind {
            DueKind::Effects => {
                effects::drain_through(runtime, states, room, native, map, due, now).await?
            }
            DueKind::Massive => {
                massive::drive_one_due(
                    runtime, states, attack, notices, room, native, map, due, now,
                )
                .await?
            }
            DueKind::PortalCycle => {
                portals::plan_through(runtime, states, room, native, due, now, true)?
            }
            DueKind::BakFirstThink => {
                if !states
                    .rotten_blood_callbacks
                    .advanced
                    .first_think
                    .as_ref()
                    .is_some_and(|p| p.resolved)
                {
                    return Err(());
                }
                drive_thinks(runtime, states, room, native, &[], now).await?;
            }
            DueKind::PortalItem | DueKind::Footprint => return Err(()),
        }
    }
    Ok(())
}
#[allow(
    clippy::too_many_arguments,
    reason = "actual native think consumes separately fenced runtime, map and Player owners"
)]
pub(super) async fn drive(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    notices: &ServerMessageHub,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    occurrences: &[ThinkOccurrence],
    now: u64,
) -> Result<Option<u64>, ()> {
    effects::drain(runtime, states, room, native, map, now).await?;
    massive::drive(runtime, states, attack, notices, room, native, map, now).await?;
    drive_thinks(runtime, states, room, native, occurrences, now).await?;
    effects::drain(runtime, states, room, native, map, now).await?;
    portals::plan(runtime, states, room, native, now)?;
    Ok(states.rotten_blood_callbacks.advanced.next_due_time())
}

#[allow(clippy::too_many_arguments)]
async fn drive_thinks(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    occurrences: &[ThinkOccurrence],
    now: u64,
) -> Result<(), ()> {
    let retained = states
        .rotten_blood_callbacks
        .advanced
        .first_think
        .as_ref()
        .filter(|p| p.resolved)
        .map(|p| p.occurrence);
    let mut work = Vec::with_capacity(occurrences.len() + usize::from(retained.is_some()));
    if let Some(occurrence) = retained {
        work.push(occurrence);
    }
    for occurrence in occurrences {
        if !work.contains(occurrence) {
            work.push(*occurrence);
        }
    }
    for occurrence in &work {
        let actor = occurrence.actor;
        let retained_sources = states
            .rotten_blood_callbacks
            .advanced
            .first_think
            .as_ref()
            .filter(|pending| pending.resolved && pending.occurrence == *occurrence)
            .map(|pending| pending.sources.clone());
        let Some(key) =
            crate::gameplay_transport::host::soul_war::source_actor(runtime, native, actor)
        else {
            continue;
        };
        let Some(kind) = source_room(&key) else {
            continue;
        };
        if room.pinned_activity_source_room() != Some(kind)
            || if retained_sources.is_some() {
                !runtime
                    .source_creature_is_registered(actor)
                    .map_err(|_| ())?
            } else {
                !runtime.contains_live_creature(actor)
            }
        {
            continue;
        }
        if key == bak::BAKRAGORE_KEY
            && bak_preparation::await_claim(runtime, states, room, native, *occurrence, now)?
        {
            // This synchronous source callback has not committed its global
            // decision. Do not advance native AI/ordinary casts past it.
            return Err(());
        }
        if !states
            .rotten_blood_callbacks
            .advanced
            .bosses
            .iter()
            .any(|b| b.actor == actor)
        {
            if states.rotten_blood_callbacks.advanced.bosses.len() >= 8 {
                return Err(());
            }
            let source = if let Some(sources) = &retained_sources {
                Arc::clone(&sources.spawn)
            } else {
                Arc::new(
                    runtime
                        .qualify_rotten_blood_spawn_source(actor, native)
                        .map_err(|_| ())?,
                )
            };
            let portal_source = if let Some(sources) = &retained_sources {
                Arc::clone(&sources.portal)
            } else {
                Arc::new(crate::durability::creature_source_items::RottenPortalSource::from_current_native_think(runtime,room,native,occurrence).map_err(|_| ())?)
            };
            let engine = match key.as_str() {
                vem::VEMIATH_KEY => Engine::Vemiath {
                    think: Default::default(),
                    agony: Default::default(),
                },
                chag::CHAGORZ_KEY => Engine::Chagorz(Default::default()),
                _ => Engine::Bakragore {
                    think: Default::default(),
                    agony: Default::default(),
                },
            };
            let paused = states
                .rotten_blood_callbacks
                .advanced
                .paused_centres
                .contains(&center(&key));
            states
                .rotten_blood_callbacks
                .advanced
                .bosses
                .push(AdvancedBoss {
                    actor,
                    key: key.clone(),
                    source,
                    last: None,
                    engine,
                    players: Vec::new(),
                    next_player: 0,
                    teleport: chag::TeleportCycle::new(center(&key)),
                    essence_count: None,
                    portal_source,
                    portal_ordinal: 0,
                    paused,
                });
        }
        let index = states
            .rotten_blood_callbacks
            .advanced
            .bosses
            .iter()
            .position(|b| b.actor == actor)
            .ok_or(())?;
        if states.rotten_blood_callbacks.advanced.bosses[index]
            .last
            .is_some_and(|last| last >= occurrence.sequence)
        {
            continue;
        }
        let census = runtime.positioned_actor_census().map_err(|_| ())?;
        let boss_pos = pos(runtime
            .read_actor_position(actor)
            .map_err(|_| ())?
            .position());
        let mut players = Vec::new();
        for (a, p, s) in &census {
            let Some(session) = s else {
                continue;
            };
            let Some(player) = states.get(runtime, *a, *session) else {
                continue;
            };
            if player.vitals().health == 0 {
                continue;
            }
            let max_health = player.vitals().max_health;
            let taint = states
                .rotten_blood_callbacks
                .taint(*a, *session)
                .ok_or(())?;
            let boss = &mut states.rotten_blood_callbacks.advanced.bosses[index];
            let id = if let Some((_, _, id)) = boss
                .players
                .iter()
                .find(|(known, s, _)| known == a && s == session)
            {
                *id
            } else {
                if boss.players.len() >= 64 {
                    return Err(());
                }
                boss.next_player = boss.next_player.checked_add(1).ok_or(())?;
                boss.players.push((*a, *session, boss.next_player));
                boss.next_player
            };
            players.push(Player {
                actor: *a,
                session: *session,
                id,
                position: pos(p.position()),
                max_health,
                taint,
            });
        }
        let maximum = players
            .iter()
            .filter(|p| near(center(&key), p.position, ROTTEN_ROOMS.radius))
            .map(|p| p.taint)
            .max()
            .unwrap_or(0);
        let count = |child: &str, range: u32| {
            census
                .iter()
                .filter(|(a, p, s)| {
                    s.is_none()
                        && runtime.contains_live_creature(*a)
                        && near(boss_pos, pos(p.position()), range)
                        && crate::gameplay_transport::host::soul_war::source_actor(
                            runtime, native, *a,
                        )
                        .as_deref()
                            == Some(child)
                })
                .count()
                .min(255) as u8
        };
        let jaw_count = count(
            vem::ELDER_BLOODJAW_KEY,
            if key == vem::VEMIATH_KEY {
                ROTTEN_ROOMS.vemiath_range
            } else if key == bak::BAKRAGORE_KEY {
                ROTTEN_ROOMS.bakragore_range
            } else {
                ROTTEN_ROOMS.radius
            },
        );
        let pillar_count = count(
            vem::PILLAR_KEY,
            if key == vem::VEMIATH_KEY {
                ROTTEN_ROOMS.vemiath_range
            } else if key == bak::BAKRAGORE_KEY {
                ROTTEN_ROOMS.bakragore_range
            } else {
                ROTTEN_ROOMS.pillar_range
            },
        );
        let mushroom_count = count(bak::MUSHROOM_KEY, ROTTEN_ROOMS.bakragore_range);
        let icon = if let Some(sources) = &retained_sources {
            Arc::clone(&sources.icon)
        } else {
            Arc::new(
                runtime
                    .qualify_rotten_blood_icon_source(actor, native)
                    .map_err(|_| ())?,
            )
        };
        let active_essences = if key == bak::BAKRAGORE_KEY {
            let mask = states
                .rotten_blood_callbacks
                .prepared_bak
                .as_ref()
                .and_then(|proof| proof.current_mask(runtime))
                .ok_or(())?;
            // Both the source FLAMES and donor ESSENCES use this exact order:
            // Murcion, Ichgahal, Chagorz, Vemiath. An absent header refuses;
            // only an actual sealed zero header means no prepared essences.
            std::array::from_fn(|index| mask & (1 << index) != 0)
        } else {
            [false; 4]
        };
        let callback_now = states
            .rotten_blood_callbacks
            .advanced
            .first_think
            .as_ref()
            .filter(|p| p.resolved && p.occurrence == *occurrence)
            .map_or(now, |p| p.started_us);
        let boss = &mut states.rotten_blood_callbacks.advanced.bosses[index];
        let mut engine = boss.engine.clone();
        let planned = plan::plan(
            &mut engine,
            boss_pos,
            &players,
            elder::bloodjaw_target_count(maximum),
            jaw_count,
            pillar_count,
            mushroom_count,
            callback_now / 1000,
            boss.paused,
            active_essences,
            census.iter().any(|(a, p, session)| {
                session.is_none()
                    && runtime.contains_live_creature(*a)
                    && near(center(&key), pos(p.position()), ROTTEN_ROOMS.radius)
                    && crate::gameplay_transport::host::soul_war::source_actor(runtime, native, *a)
                        .as_deref()
                        == Some(bak::ELDER_BLOODJAW_KEY)
            }),
        )?;
        if states.rotten_blood_callbacks.advanced.pending.len() + planned.len() > 128 {
            return Err(());
        }
        let boss = &mut states.rotten_blood_callbacks.advanced.bosses[index];
        for (ordinal, effect) in planned.into_iter().enumerate() {
            use plan::Planned as P;
            let effect = match effect {
                P::StartTeleport => {
                    boss.teleport.start(callback_now / 1000);
                    continue;
                }
                P::EssenceCount(count) => {
                    boss.essence_count = Some(count);
                    continue;
                }
                P::ResetEssence => continue,
                P::Spawn {
                    key,
                    around,
                    offset,
                    close,
                } => AdvancedEffect::Spawn {
                    source: Arc::clone(&boss.source),
                    parent: actor,
                    sequence: occurrence.sequence,
                    ordinal: ordinal as u64 + 1,
                    key,
                    around,
                    offset,
                    close,
                },
                P::Icon { id, count } => {
                    let Some(player) = players.iter().find(|p| p.id == id) else {
                        return Err(());
                    };
                    AdvancedEffect::Icon {
                        source: Arc::clone(&icon),
                        actor: player.actor,
                        session: player.session,
                        count,
                    }
                }
                P::Damage { id, amount } => {
                    let Some(player) = players.iter().find(|p| p.id == id) else {
                        return Err(());
                    };
                    AdvancedEffect::Damage {
                        source: Arc::clone(&icon),
                        boss: actor,
                        actor: player.actor,
                        session: player.session,
                        amount,
                    }
                }
                P::Transform { at, from, to } => AdvancedEffect::Transform { at, from, to },
            };
            states
                .rotten_blood_callbacks
                .advanced
                .pending
                .push_back((callback_now, effect));
        }
        let boss = &mut states.rotten_blood_callbacks.advanced.bosses[index];
        boss.engine = engine;
        boss.last = Some(occurrence.sequence);
        if states
            .rotten_blood_callbacks
            .advanced
            .first_think
            .as_ref()
            .is_some_and(|pending| pending.resolved && pending.occurrence == *occurrence)
        {
            states.rotten_blood_callbacks.advanced.first_think = None;
        }
    }
    Ok(())
}
