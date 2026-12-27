//! Core part of `gameplay_transport::source_death::soul_war`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::super::BundleCollisionIndexExt;
use super::super::ConnectionIdentifiers;
use super::*;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use oteryn_gameplay_quests::quest::soul_war::SoulWarBoss;
use std::sync::Arc;

#[derive(Debug)]
pub struct Killer {
    actor: ExactActorRef,
    pub session: GameSessionId,
    character: [u8; 16],
    lease: u64,
    damage: u64,
}

#[derive(Debug)]
pub struct Retained {
    begin: SourceCreatureDeathSeal,
    index: usize,
    pub killers: Vec<Killer>,
    actors: Vec<ExactActorRef>,
    pub reward: Option<(
        super::super::kill_reward::PendingKillSettlement,
        oteryn_gameplay_foundation::scheduled_events::EventRates,
    )>,
}

#[derive(Debug, Clone)]
pub struct SoulWarAction(pub Arc<Retained>);

impl PartialEq for SoulWarAction {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for SoulWarAction {}

impl SoulWarAction {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        attack: &attack::ChannelAttackStates,
        begin: &SourceCreatureDeathSeal,
        index: usize,
        now_us: u64,
    ) -> Result<Option<Self>, SourceDeathHold> {
        let boss = match begin.events().get(index).ok_or(())?.name() {
            "SoulWarBossesDeath" => {
                let boss = SoulWarBoss::from_creature(begin.definition_key()).ok_or(())?;
                if boss == SoulWarBoss::Megalomania {
                    return Err(SourceDeathHold(None));
                }
                boss
            }
            "MegalomaniaDeath" => SoulWarBoss::Megalomania,
            _ => return Ok(None),
        };
        if SoulWarBoss::from_creature(begin.definition_key()) != Some(boss)
            || !begin.current_for(runtime)
        {
            return Err(SourceDeathHold(None));
        }
        let census = runtime.positioned_actor_census().map_err(|_| ())?;
        let mut killers = Vec::new();
        // Crystal201189f creature.lua:219-240 uses Player(cid), not a summon master,
        // and the callback's current clock. config.lua.dist:40 fixes PZ_LOCKED=60000ms.
        for share in runtime
            .source_player_damage_shares(begin.actor())
            .map_err(|_| ())?
        {
            if share.total == 0
                || !share.last_damage_at_ms.is_some_and(|at| {
                    (now_us / 1000)
                        .checked_sub(at)
                        .is_some_and(|age| age <= 60_000)
                })
            {
                continue;
            }
            let Some(session) = census
                .iter()
                .find(|(actor, _, _)| *actor == share.actor)
                .and_then(|(_, _, session)| *session)
            else {
                continue;
            };
            let lease = runtime
                .bound_attacker_lease(share.actor, session)
                .map_err(|_| ())?;
            if lease.character_id() != share.character {
                return Err(SourceDeathHold(None));
            }
            killers.push(Killer {
                actor: share.actor,
                session,
                character: *share.character.as_bytes(),
                lease: lease.generation(),
                damage: share.total,
            });
        }
        killers.sort_by(|a, b| b.damage.cmp(&a.damage).then(a.character.cmp(&b.character)));
        let reward = attack.kills().source_death_experience(runtime, begin)?;
        if reward.is_none()
            && (!killers.is_empty() || begin.has_reward_damage_credit())
            && attack
                .kills()
                .source_drop_refusal(runtime, begin)?
                .is_none()
            && !kill_settlement_ended(runtime, begin)
        {
            return Err(SourceDeathHold(Some("kill_record_absent")));
        }
        let actors = killers.iter().map(|killer| killer.actor).collect();
        Ok(Some(Self(Arc::new(Retained {
            begin: begin.clone(),
            index,
            killers,
            actors,
            reward,
        }))))
    }

    pub fn actors(&self) -> &[ExactActorRef] {
        &self.0.actors
    }

    pub fn current_for(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.0.begin.current_for(runtime)
            && runtime
                .source_creature_death_event_index(&self.0.begin)
                .ok()
                == Some(Some(self.0.index))
            && self.0.killers.iter().all(|killer| {
                runtime
                    .bound_attacker_lease(killer.actor, killer.session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == &killer.character
                            && lease.generation() == killer.lease
                    })
            })
    }

    pub fn matches_entry(&self, entry: &super::super::kill_reward::PendingKillSettlement) -> bool {
        entry.target == self.0.begin.actor()
            && entry.facts.death == self.0.begin.death_key()
            && entry.creature == self.0.begin.definition_key()
    }

    pub fn credits(&self, fence: &CurrentCharacterGameplayFence) -> bool {
        fence.runtime_scope == self.0.begin.death_key().runtime_scope()
            && fence.scope_ownership_generation
                == self.0.begin.death_key().scope_ownership_generation()
            && self.0.killers.iter().any(|killer| {
                fence.character_id.as_bytes() == &killer.character
                    && fence.game_session_id == killer.session
                    && fence.character_lease_generation == killer.lease
            })
    }

    pub fn contains_all_killers(
        &self,
        participants: &[(CurrentCharacterGameplayFence, bool)],
    ) -> bool {
        self.0.killers.iter().all(|killer| {
            participants.iter().any(|(fence, credited)| {
                *credited
                    && fence.character_id.as_bytes() == &killer.character
                    && fence.game_session_id == killer.session
                    && fence.character_lease_generation == killer.lease
            })
        })
    }
}
