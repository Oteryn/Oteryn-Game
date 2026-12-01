//! Crystal 201189f8 Library levers and health/death callbacks.
use super::{
    NativePhaseOwner, Plan, Role, health_floor,
    library_finale::Finale,
    library_forms::{FormFight, LOKATHMOR, MAZZINOR},
    library_oberon::Oberon,
};
use crate::bosses::source_callbacks::oberon_think::OBERON_KEY;
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
    OwnerDamageCommand,
};

const GHULOSH: &str = "oteryn:creature.ghulosh";
const DEATHGAZE: &str = "oteryn:creature.ghulosh_deathgaze";
const BOOK: &str = "oteryn:creature.the_book_of_death";
const CONCENTRATED: &str = "oteryn:creature.concentrated_death";
const GORZINDEL: &str = "oteryn:creature.gorzindel";
const TOME: &str = "oteryn:creature.stolen_tome_of_portals";
const TOME_RESPAWN_US: u64 = 10_000_000;
const MEAN_MINION: &str = "oteryn:creature.mean_minion";
const GORZINDEL_KNOWLEDGE: &[Role] = &[
    role("oteryn:creature.stolen_knowledge_of_armor"),
    role("oteryn:creature.stolen_knowledge_of_summoning"),
    role("oteryn:creature.stolen_knowledge_of_lifesteal"),
    role("oteryn:creature.stolen_knowledge_of_spells"),
    role("oteryn:creature.stolen_knowledge_of_healing"),
    role(GORZINDEL),
];
const GHULOSH_ROLES: &[Role] = &[role(GHULOSH)];
const THRESHOLDS: [u8; 3] = [75, 50, 25];
const BOOK_RESPAWN_US: u64 = 12_000_000;
const KNOWLEDGE_CLEAR_US: u64 = 1_000_000;

const fn role(creature: &'static str) -> Role {
    Role { creature, after: 0 }
}

#[derive(Debug)]
enum BookCycle {
    Book(ExactActorRef),
    Release(MovementLocalPosition),
    Concentrated(ExactActorRef),
    Respawn(Option<u64>),
}

#[derive(Debug)]
struct Ghulosh {
    boss: ExactActorRef,
    book: BookCycle,
    book_home: MovementLocalPosition,
    threshold: usize,
    deathgaze: bool,
    reflections: u8,
    last_beam: Option<[u8; 32]>,
    wrath_pending: bool,
}

#[derive(Debug)]
struct TomePortal {
    at: MovementLocalPosition,
    until: u64,
}

#[derive(Clone, Copy, Debug)]
struct SideRoomVisit {
    actor: ExactActorRef,
    session: GameSessionId,
    until: u64,
}

pub const TOME_PORTAL: u16 = 1949;
pub const VORTEX: u16 = 28673;
pub const VORTEX_ACTION: u16 = 4951;
pub const TOME_ACTION: u16 = 4952;

#[derive(Debug)]
struct Gorzindel {
    boss: ExactActorRef,
    minion: ExactActorRef,
    unlock: Option<u64>,
    tome: Option<ExactActorRef>,
    destination: [MovementLocalPosition; 5],
    portal: Option<TomePortal>,
    visits: [Option<SideRoomVisit>; 5],
    return_pos: MovementLocalPosition,
}

#[derive(Debug)]
enum Mechanic {
    Finale(Finale),
    Forms(FormFight),
    Ghulosh(Ghulosh),
    Gorzindel(Box<Gorzindel>),
    Oberon(Oberon),
}

#[derive(Debug)]
pub struct LibraryEncounter {
    phase: NativePhaseOwner,
    mechanic: Mechanic,
    admitted: Vec<ExactActorRef>,
    cleared_at: Option<u64>,
}

impl LibraryEncounter {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        players: &[(ExactActorRef, GameSessionId)],
        actors: &[ExactActorRef],
        now: u64,
    ) -> Result<Self, CarrierError> {
        if actors.is_empty() {
            let (phase, finale) = Finale::bind(runtime, players, now)?;
            return Ok(Self {
                phase,
                mechanic: Mechanic::Finale(finale),
                admitted: Vec::new(),
                cleared_at: None,
            });
        }
        let boss = *actors.first().ok_or(CarrierError::CreatureTargetMismatch)?;
        let find = |key: &str| {
            actors
                .iter()
                .copied()
                .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
                .ok_or(CarrierError::CreatureTargetMismatch)
        };
        let (phase, mechanic) = if runtime.matches_live_creature_identity(boss, GHULOSH.as_bytes())
        {
            let book = find(BOOK)?;
            runtime.companion_policy(DEATHGAZE)?;
            runtime.companion_policy(CONCENTRATED)?;
            let book_home = runtime.read_actor_position(book)?.position();
            let phase = NativePhaseOwner::bind(
                runtime,
                Plan {
                    roles: GHULOSH_ROLES,
                    terminal: 1,
                },
                players,
            )?;
            runtime.set_encounter_damage_floor(
                boss,
                Some(health_floor(
                    runtime.companion_policy(GHULOSH)?.maximum_health,
                    THRESHOLDS[0],
                )),
            )?;
            (
                phase,
                Mechanic::Ghulosh(Ghulosh {
                    boss,
                    book: BookCycle::Book(book),
                    book_home,
                    threshold: 0,
                    deathgaze: false,
                    reflections: 0,
                    last_beam: None,
                    wrath_pending: false,
                }),
            )
        } else if runtime.matches_live_creature_identity(boss, OBERON_KEY.as_bytes()) {
            let (phase, fight) = Oberon::bind(runtime, players, boss)?;
            (phase, Mechanic::Oberon(fight))
        } else if [LOKATHMOR, MAZZINOR]
            .into_iter()
            .any(|key| runtime.matches_live_creature_identity(boss, key.as_bytes()))
        {
            let (phase, fight) = FormFight::bind(runtime, boss, players, now, actors)?;
            (phase, Mechanic::Forms(fight))
        } else {
            let mut phase = NativePhaseOwner::bind(
                runtime,
                Plan {
                    roles: GORZINDEL_KNOWLEDGE,
                    terminal: 1 << 5,
                },
                players,
            )?;
            for (i, node) in GORZINDEL_KNOWLEDGE.iter().enumerate() {
                let actor = find(node.creature)?;
                phase.attach(runtime, i, actor)?;
            }
            let minion = find(MEAN_MINION)?;
            let tome = find(TOME)?;
            let mut destination = [runtime.read_actor_position(tome)?.position(); 5];
            for (i, at) in destination.iter_mut().enumerate() {
                let knowledge = phase.actors[i].ok_or(CarrierError::CreatureTargetMismatch)?;
                *at = runtime.read_actor_position(knowledge)?.position();
                // Use the adjoining retained floor tile so the destination
                // does not conflict with the live book's exact occupancy.
                at.y = at.y.checked_sub(1).ok_or(CarrierError::PlanConflict)?;
            }
            runtime.set_encounter_damage_floor(
                boss,
                Some(runtime.companion_policy(GORZINDEL)?.maximum_health),
            )?;
            (
                phase,
                Mechanic::Gorzindel(Box::new(Gorzindel {
                    boss,
                    minion,
                    unlock: None,
                    tome: Some(tome),
                    destination,
                    portal: None,
                    visits: [None; 5],
                    return_pos: MovementLocalPosition {
                        x: 32687,
                        y: 32719,
                        floor: 10,
                    },
                })),
            )
        };
        Ok(Self {
            phase,
            mechanic,
            admitted: actors.to_vec(),
            cleared_at: None,
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        self.phase.current(runtime).is_ok()
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.phase.actors.contains(&Some(actor))
            || match &self.mechanic {
                Mechanic::Ghulosh(fight) => {
                    fight.boss == actor
                        || matches!(fight.book, BookCycle::Book(book) | BookCycle::Concentrated(book) if book == actor)
                }
                Mechanic::Gorzindel(fight) => fight.tome == Some(actor),
                Mechanic::Finale(_) | Mechanic::Oberon(_) => false,
                Mechanic::Forms(fight) => {
                    fight.knowledge() == Some(actor) || fight.tracks_wild_knowledge(actor)
                }
            }
    }

    pub fn contains_terminal(&self, actor: ExactActorRef) -> bool {
        match &self.mechanic {
            Mechanic::Ghulosh(_) => self.phase.actors[0] == Some(actor),
            Mechanic::Gorzindel(fight) => fight.boss == actor,
            Mechanic::Finale(_) => Finale::terminal(&self.phase, actor),
            Mechanic::Forms(_) | Mechanic::Oberon(_) => self.phase.actors[0] == Some(actor),
        }
    }

    pub fn projected_death(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Result<bool, CarrierError> {
        self.phase.current(runtime)?;
        if let Mechanic::Ghulosh(fight) = &mut self.mechanic {
            match fight.book {
                BookCycle::Book(book) if book == actor => {
                    let (_, at) = runtime.borrow_combat_death().projected_death(actor)?;
                    fight.book = BookCycle::Release(at);
                    return Ok(true);
                }
                BookCycle::Concentrated(concentrated) if concentrated == actor => {
                    runtime.borrow_combat_death().projected_death(actor)?;
                    fight.book = BookCycle::Respawn(None);
                    return Ok(true);
                }
                _ => {}
            }
        }
        if let Mechanic::Gorzindel(fight) = &mut self.mechanic
            && fight.tome == Some(actor)
        {
            let death = runtime.borrow_combat_death();
            let (_, at) = death.projected_death(actor)?;
            let until = death
                .projected_death_at_ms(actor)?
                .map(|ms| ms.saturating_mul(1_000).saturating_add(TOME_RESPAWN_US))
                .unwrap_or(0);
            fight.portal = Some(TomePortal { at, until });
            fight.tome = None;
            return Ok(true);
        }
        if let Mechanic::Forms(fight) = &mut self.mechanic
            && fight.tracks_wild_knowledge(actor)
        {
            let death = runtime.borrow_combat_death();
            let (_, at) = death.projected_death(actor)?;
            let now = death
                .projected_death_at_ms(actor)?
                .unwrap_or_default()
                .saturating_mul(1000);
            fight.note_wild_knowledge_death(actor, at, now);
            return Ok(true);
        }
        if let Mechanic::Forms(fight) = &mut self.mechanic
            && fight.knowledge() == Some(actor)
        {
            runtime.borrow_combat_death().projected_death(actor)?;
            fight.note_knowledge_death();
            return Ok(true);
        }
        self.phase.projected_death(runtime, actor)
    }

    pub fn take_speech(&mut self) -> Option<(ExactActorRef, &'static str)> {
        match &mut self.mechanic {
            Mechanic::Oberon(fight) => fight.take_cue(),
            Mechanic::Ghulosh(fight) => {
                std::mem::take(&mut fight.wrath_pending).then_some((fight.boss, "FEEL MY WRATH!!"))
            }
            _ => None,
        }
    }

    pub fn owns_deathgaze(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
        self.is_current(runtime)
            && matches!(&self.mechanic, Mechanic::Ghulosh(fight) if fight.deathgaze && fight.boss == actor)
    }

    pub fn commit_deathgaze_beam(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        issuer: ExactActorRef,
        occurrence: &str,
        tiles: &[MovementLocalPosition],
        damage: u32,
        now: u64,
    ) -> Result<(), CarrierError> {
        use oteryn_simulation_determinism::{
            DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
        };
        use sha2::{Digest, Sha256};
        self.phase.current(runtime)?;
        let Mechanic::Ghulosh(fight) = &mut self.mechanic else {
            return Err(CarrierError::PlanConflict);
        };
        if !fight.deathgaze || fight.boss != issuer {
            return Err(CarrierError::PlanConflict);
        }
        let digest: [u8; 32] = Sha256::digest(occurrence.as_bytes()).into();
        if fight.last_beam == Some(digest) {
            return Ok(());
        }
        if let BookCycle::Concentrated(concentrated) = fight.book
            && runtime.contains_live_creature(concentrated)
            && tiles.contains(&runtime.read_actor_position(concentrated)?.position())
        {
            let mut seed = [0; 16];
            seed.copy_from_slice(&digest[..16]);
            let draw = deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
                DecisionOccurrenceId::from_bytes(seed),
                "ghulosh_reflection",
                0,
            )
            .map_err(|_| CarrierError::PlanConflict)?;
            let reflected =
                oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(draw, 6_000, 8_600);
            let original = runtime.encounter_parts().0.clone();
            let apply = (|| {
                let mut binding = occurrence.as_bytes().to_vec();
                binding.push(0);
                binding.extend_from_slice(&digest);
                let hit = runtime.borrow_exact_actor_commit_at_us(now).commit_damage(
                    concentrated,
                    OwnerDamageCommand {
                        target: CONCENTRATED.as_bytes(),
                        occurrence: occurrence.as_bytes(),
                        binding: &binding,
                        damage: i64::from(damage),
                    },
                )?;
                if !hit.applied {
                    return Ok(None);
                }
                let max_health = runtime.companion_policy(DEATHGAZE)?.maximum_health;
                let health = runtime.companion_snapshot(issuer)?.health;
                if health > 1 {
                    runtime.set_encounter_damage_floor(issuer, Some(1))?;
                    runtime.borrow_exact_actor_commit_at_us(now).commit_damage(
                        issuer,
                        OwnerDamageCommand {
                            target: DEATHGAZE.as_bytes(),
                            occurrence: occurrence.as_bytes(),
                            binding: &binding,
                            damage: reflected.min(health - 1),
                        },
                    )?;
                    runtime.set_encounter_damage_floor(issuer, Some(max_health))?;
                }
                Ok::<_, CarrierError>(Some(hit.health_after == 0))
            })();
            let lethal = match apply {
                Ok(Some(lethal)) => lethal,
                Ok(None) => return Ok(()),
                Err(error) => {
                    *runtime.encounter_parts_mut().0 = original;
                    return Err(error);
                }
            };
            if lethal {
                fight.book = BookCycle::Respawn(Some(now.saturating_add(BOOK_RESPAWN_US)));
            }
            fight.reflections = fight.reflections.saturating_add(1);
        }
        fight.last_beam = Some(digest);
        Ok(())
    }

    pub fn answer_oberon(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        words: &str,
    ) -> Result<bool, CarrierError> {
        let Mechanic::Oberon(fight) = &mut self.mechanic else {
            return Ok(false);
        };
        self.phase.current(runtime)?;
        if !self.phase.participants.contains(&(player, session))
            || runtime.player_control_facts(player, session).is_err()
        {
            return Ok(false);
        }
        fight.answer(runtime, player, words)
    }

    pub fn unleash_desk(
        &mut self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        if self.phase.current(runtime).is_err()
            || !self.phase.participants.contains(&(player, session))
            || runtime.player_control_facts(player, session).is_err()
            || position != FormFight::desk()
        {
            return false;
        }
        let Mechanic::Forms(fight) = &mut self.mechanic else {
            return false;
        };
        fight.unleash()
    }

    pub fn exit_due(
        &mut self,
        runtime: &ChannelRuntimeV1,
        now: u64,
        expired: bool,
    ) -> Result<bool, CarrierError> {
        if self.victors(runtime)?.is_none() {
            return Ok(expired);
        }
        if matches!(self.mechanic, Mechanic::Finale(_)) {
            let cleared = *self.cleared_at.get_or_insert(now);
            return Ok(now.saturating_sub(cleared) >= 60_000_000);
        }
        Ok(true)
    }

    pub fn exit_position(&self) -> MovementLocalPosition {
        let (x, y, floor) = match &self.mechanic {
            Mechanic::Ghulosh(_) => (32660, 32713, 13),
            Mechanic::Gorzindel(_) => (32660, 32734, 12),
            Mechanic::Finale(_) => (32480, 32599, 15),
            Mechanic::Forms(fight) => return fight.exit_position(),
            Mechanic::Oberon(_) => (33297, 31285, 9),
        };
        MovementLocalPosition { x, y, floor }
    }

    pub fn scene_items(&self, now: u64) -> Vec<(MovementLocalPosition, u16, u16, bool)> {
        match &self.mechanic {
            Mechanic::Gorzindel(fight) => fight
                .portal
                .iter()
                .map(|p| {
                    (
                        p.at,
                        TOME_PORTAL,
                        TOME_ACTION,
                        p.until == 0 || now < p.until,
                    )
                })
                .collect(),
            Mechanic::Forms(fight) => fight
                .vortexes
                .iter()
                .map(|&(at, until)| (at, VORTEX, VORTEX_ACTION, now < until))
                .collect(),
            _ => Vec::new(),
        }
    }

    pub fn discard_expired_vortexes(&mut self, now: u64) {
        if let Mechanic::Forms(fight) = &mut self.mechanic {
            fight.vortexes.retain(|&(_, until)| now < until);
        }
    }

    pub fn admitted_step(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> bool {
        self.is_current(runtime)
            && self.phase.participants.contains(&(actor, session))
            && runtime
                .player_control_facts(actor, session)
                .is_ok_and(|facts| facts.control_loss.is_none())
    }

    pub fn free_side_room(
        &self,
        now: u64,
        source: MovementLocalPosition,
        actor: ExactActorRef,
    ) -> Option<(usize, MovementLocalPosition)> {
        let Mechanic::Gorzindel(fight) = &self.mechanic else {
            return None;
        };
        fight
            .portal
            .as_ref()
            .filter(|portal| portal.at == source && now < portal.until)?;
        if fight
            .visits
            .iter()
            .flatten()
            .any(|visit| visit.actor == actor)
        {
            return None;
        }
        fight
            .visits
            .iter()
            .position(Option::is_none)
            .map(|index| (index, fight.destination[index]))
    }

    pub fn enter_side_room(
        &mut self,
        slot: usize,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) {
        if let Mechanic::Gorzindel(fight) = &mut self.mechanic
            && let Some(visit) = fight.visits.get_mut(slot)
        {
            *visit = Some(SideRoomVisit {
                actor,
                session,
                until: now.saturating_add(TOME_RESPAWN_US),
            });
        }
    }

    pub fn due_return(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        now: u64,
    ) -> Option<MovementLocalPosition> {
        let Mechanic::Gorzindel(fight) = &self.mechanic else {
            return None;
        };
        fight
            .visits
            .iter()
            .flatten()
            .any(|visit| visit.actor == actor && visit.session == session && now >= visit.until)
            .then_some(fight.return_pos)
    }

    pub fn finish_return(&mut self, actor: ExactActorRef, session: GameSessionId) {
        if let Mechanic::Gorzindel(fight) = &mut self.mechanic {
            for visit in &mut fight.visits {
                if visit.is_some_and(|visit| visit.actor == actor && visit.session == session) {
                    *visit = None;
                }
            }
        }
    }

    pub fn consume_vortex(&mut self, at: MovementLocalPosition) {
        if let Mechanic::Forms(fight) = &mut self.mechanic {
            fight.vortexes.retain(|&(position, _)| position != at);
        }
    }

    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        self.phase.victors(runtime)
    }

    pub fn retire(&self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        let current = match &self.mechanic {
            Mechanic::Ghulosh(fight) => [
                Some(fight.boss),
                match fight.book {
                    BookCycle::Book(actor) | BookCycle::Concentrated(actor) => Some(actor),
                    _ => None,
                },
            ],
            Mechanic::Gorzindel(fight) => [fight.tome, None],
            Mechanic::Forms(fight) => [Some(fight.boss), fight.knowledge()],
            Mechanic::Oberon(fight) => {
                fight.retire(runtime)?;
                [None, None]
            }
            Mechanic::Finale(fight) => {
                fight.retire_raids(runtime)?;
                [None, None]
            }
        };
        for actor in self
            .admitted
            .iter()
            .copied()
            .chain(self.phase.actors.iter().copied().flatten())
            .chain(current.into_iter().flatten())
        {
            if runtime.contains_live_creature(actor) {
                runtime.remove_encounter_actor(actor)?;
            }
        }
        Ok(())
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        draw: impl FnMut(u32) -> u32,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        self.phase.current(runtime)?;
        if self.phase.progress.completed() {
            return Ok(());
        }
        match &mut self.mechanic {
            Mechanic::Ghulosh(fight) => fight.advance(&mut self.phase, runtime, now, map_admits),
            Mechanic::Finale(fight) => fight.advance(&mut self.phase, runtime, now, map_admits),
            Mechanic::Forms(fight) => fight.advance(&mut self.phase, runtime, now, map_admits),
            Mechanic::Oberon(fight) => fight.advance(runtime, draw, map_admits),
            Mechanic::Gorzindel(fight) => {
                for visit in &mut fight.visits {
                    if visit.is_some_and(|visit| {
                        runtime
                            .player_control_facts(visit.actor, visit.session)
                            .is_err()
                    }) {
                        *visit = None;
                    }
                }
                if let Some(portal) = &mut fight.portal {
                    if portal.until == 0 {
                        portal.until = now.saturating_add(TOME_RESPAWN_US);
                    } else if now >= portal.until {
                        fight.tome = Some(spawn(runtime, TOME, portal.at, &map_admits)?);
                        fight.portal = None;
                    }
                }
                let all_knowledge = (1 << (GORZINDEL_KNOWLEDGE.len() - 1)) - 1;
                if self.phase.progress.dead() == all_knowledge {
                    let due = *fight
                        .unlock
                        .get_or_insert_with(|| now.saturating_add(KNOWLEDGE_CLEAR_US));
                    if now >= due {
                        if runtime.contains_live_creature(fight.minion) {
                            runtime.remove_encounter_actor(fight.minion)?;
                        }
                        runtime.set_encounter_damage_floor(fight.boss, None)?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl Ghulosh {
    fn advance(
        &mut self,
        phase: &mut NativePhaseOwner,
        runtime: &mut ChannelRuntimeV1,
        now: u64,
        map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
    ) -> Result<(), CarrierError> {
        match self.book {
            BookCycle::Release(at) => {
                self.book = BookCycle::Concentrated(spawn(runtime, CONCENTRATED, at, &map_admits)?)
            }
            BookCycle::Respawn(None) => {
                self.book = BookCycle::Respawn(Some(now.saturating_add(BOOK_RESPAWN_US)))
            }
            BookCycle::Respawn(Some(due)) if now >= due => {
                self.book = BookCycle::Book(spawn(runtime, BOOK, self.book_home, &map_admits)?)
            }
            _ => {}
        }

        let Some(&threshold) = THRESHOLDS.get(self.threshold) else {
            return Ok(());
        };
        if !self.deathgaze {
            let maximum = runtime.companion_policy(GHULOSH)?.maximum_health;
            let health = runtime
                .live_creature_health(self.boss)
                .ok_or(CarrierError::CreatureTargetMismatch)?;
            if health <= health_floor(maximum, threshold) as u64 {
                self.boss =
                    phase.replace_form(runtime, self.boss, DEATHGAZE, Some(100), map_admits)?;
                self.deathgaze = true;
                self.reflections = 0;
                self.last_beam = None;
                self.wrath_pending = true;
            }
            return Ok(());
        }
        let required = if self.threshold + 1 == THRESHOLDS.len() {
            3
        } else {
            1
        };
        if self.reflections < required {
            return Ok(());
        }
        let next = self.threshold + 1;
        self.boss = phase.replace_form(
            runtime,
            self.boss,
            GHULOSH,
            THRESHOLDS.get(next).copied(),
            map_admits,
        )?;
        self.deathgaze = false;
        self.threshold = next;
        if next == THRESHOLDS.len() {
            phase.attach(runtime, 0, self.boss)?;
        }
        Ok(())
    }
}

pub(super) fn spawn(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    at: MovementLocalPosition,
    map_admits: impl Fn(&ChannelRuntimeV1, MovementLocalPosition) -> bool,
) -> Result<ExactActorRef, CarrierError> {
    if !map_admits(runtime, at) {
        return Err(CarrierError::PlanConflict);
    }
    let health = runtime.companion_policy(key)?.maximum_health;
    Ok(runtime.commit_quest_creature_spawn(&[(key, health, at)])?[0])
}
