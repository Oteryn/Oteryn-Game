//! Crystal 201189f8 Library levers and health/death callbacks.
use super::{
    NativePhaseOwner, Plan, Role, health_floor, library_finale::Finale, library_forms::FormFight,
    library_oberon::Oberon,
};
use crate::bosses::source_callbacks::oberon_think::OBERON_KEY;
use oteryn_gameplay_entities::{
    CarrierError, ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementLocalPosition,
};

use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Library {
    ghulosh: &'static str,
    deathgaze: &'static str,
    book: &'static str,
    concentrated: &'static str,
    gorzindel: &'static str,
    tome: &'static str,
    tome_respawn_us: u64,
    mean_minion: &'static str,
    thresholds: [u8; 3],
    book_respawn_us: u64,
    knowledge_clear_us: u64,
    beam_interval_us: u64,
    reflected_beam_damage: u64,
    beam_range: u32,
    pub(super) lokathmor: &'static str,
    pub(super) mazzinor: &'static str,
    pub(super) stuck: &'static str,
    pub(super) supercharged: &'static str,
    pub(super) wild_knowledge: &'static str,
    pub(super) dark_knowledge: &'static str,
    pub(super) vulnerable_us: u64,
    pub(super) power_surge_us: u64,
    knowledge: [&'static str; 5],
    finale: &'static str,
    oberon: &'static str,
    return_pos: (i32, i32, i16),
    pub(super) writing_desk: (i32, i32, i16),
    pub(super) dark_knowledge_spawn: (i32, i32, i16),
    pub(super) vortex_us: u64,
    pub(super) trap_health_percent: u8,
    wrath: &'static str,
}

#[allow(clippy::expect_used)]
pub(super) static LIBRARY: LazyLock<Library> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/secret-library-phases.json"
    ))
    .expect("invalid Secret Library phases")
});

pub(super) fn position((x, y, floor): (i32, i32, i16)) -> MovementLocalPosition {
    MovementLocalPosition { x, y, floor }
}

pub(super) struct Exits {
    ghulosh: MovementLocalPosition,
    gorzindel: MovementLocalPosition,
    finale: MovementLocalPosition,
    oberon: MovementLocalPosition,
    pub(super) lokathmor: MovementLocalPosition,
    pub(super) mazzinor: MovementLocalPosition,
    finale_delay_us: u64,
}

fn captured_exits() -> Option<Exits> {
    let levers =
        oteryn_gameplay_content::content::bosses::activity_template::captured_boss_levers().ok()?;
    let lever = |key: &str| {
        levers
            .iter()
            .find(|row| row.creature_key.as_deref() == Some(key))
    };
    let exit = |key: &str| {
        let [x, y, z] = lever(key)?.exit_position?;
        Some(position((x, y, z.try_into().ok()?)))
    };
    Some(Exits {
        ghulosh: exit(LIBRARY.ghulosh)?,
        gorzindel: exit(LIBRARY.gorzindel)?,
        finale: exit(LIBRARY.finale)?,
        oberon: exit(LIBRARY.oberon)?,
        lokathmor: exit(LIBRARY.lokathmor)?,
        mazzinor: exit(LIBRARY.mazzinor)?,
        finale_delay_us: u64::from(lever(LIBRARY.finale)?.after_kill_seconds?) * 1_000_000,
    })
}

#[allow(clippy::expect_used)]
pub(super) static EXITS: LazyLock<Exits> =
    LazyLock::new(|| captured_exits().expect("missing Library lever"));

static GHULOSH_ROLES: LazyLock<[Role; 1]> = LazyLock::new(|| [role(LIBRARY.ghulosh)]);
static GORZINDEL_KNOWLEDGE: LazyLock<[Role; 6]> = LazyLock::new(|| {
    let [armor, summoning, lifesteal, spells, healing] = LIBRARY.knowledge.map(role);
    [
        armor,
        summoning,
        lifesteal,
        spells,
        healing,
        role(LIBRARY.gorzindel),
    ]
});

#[test]
fn library_phases_load() {
    assert!(LIBRARY.thresholds.windows(2).all(|pair| pair[0] > pair[1]));
    assert!(EXITS.finale_delay_us > 0);
}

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
    wrath_pending: bool,
    next_beam: u64,
    reflected_damage_left: u64,
}

#[derive(Debug)]
struct TomePortal {
    at: MovementLocalPosition,
    until: u64,
}

/// Who is in which chamber behind the portal, and how long (Crystal movements_gorzindel.lua).
/// Each visitor has a chamber alone while one is free, and comes back after his own ten seconds.
#[derive(Debug, Default)]
struct Chambers {
    visits: Vec<(ExactActorRef, usize, u64)>,
}

impl Chambers {
    /// The chambers for the next visitor, the best first: an empty one whose knowledge lives,
    /// then any empty one. `dead` has a bit for each knowledge that is gone.
    fn offers(&self, dead: u64) -> impl Iterator<Item = usize> {
        let free = |chamber: &usize| self.visits.iter().all(|(_, taken, _)| taken != chamber);
        let gone = move |chamber: &usize| dead & (1 << *chamber) != 0;
        let chambers = (0..5).filter(free);
        let (empty, living): (Vec<_>, Vec<_>) = chambers.partition(gone);
        living.into_iter().chain(empty)
    }

    /// Notes who arrived since the last look. `players` are all players in the room.
    fn note(
        &mut self,
        destination: &[MovementLocalPosition; 5],
        players: &[(ExactActorRef, MovementLocalPosition)],
        now: u64,
    ) {
        // One who left the room, or died, gives his chamber back.
        self.visits
            .retain(|(visitor, ..)| players.iter().any(|(actor, _)| actor == visitor));
        for &(actor, at) in players {
            if self.visits.iter().any(|(visitor, ..)| *visitor == actor) {
                continue;
            }
            if let Some(chamber) = destination.iter().position(|to| {
                at.floor == to.floor && at.x.abs_diff(to.x) <= 1 && at.y.abs_diff(to.y) <= 1
            }) {
                self.visits
                    .push((actor, chamber, now.saturating_add(LIBRARY.tome_respawn_us)));
            }
        }
    }

    fn overdue(&self, now: u64) -> impl Iterator<Item = ExactActorRef> {
        self.visits
            .iter()
            .filter(move |(.., until)| now >= *until)
            .map(|(actor, ..)| *actor)
    }
}

#[derive(Debug)]
struct Gorzindel {
    boss: ExactActorRef,
    minion: ExactActorRef,
    unlock: Option<u64>,
    tome: Option<ExactActorRef>,
    destination: [MovementLocalPosition; 5],
    portal: Option<TomePortal>,
    chambers: Chambers,
    return_pos: MovementLocalPosition,
}

#[derive(Debug)]
enum Mechanic {
    Finale(Finale),
    Forms(FormFight),
    Ghulosh(Ghulosh),
    Gorzindel(Gorzindel),
    Oberon(Oberon),
}

#[derive(Debug)]
pub struct LibraryEncounter {
    phase: NativePhaseOwner,
    mechanic: Mechanic,
    admitted: Vec<ExactActorRef>,
    cleared_at: Option<u64>,
}

#[derive(Debug)]
pub struct ChargeHit {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub amount: u32,
    pub boss: ExactActorRef,
    pub until: u64,
}

impl LibraryEncounter {
    pub fn victory_source(
        &self,
        runtime: &ChannelRuntimeV1,
        death: oteryn_gameplay_entities::CreatureDeathOccurrenceKey,
    ) -> Option<&'static str> {
        self.phase.current(runtime).ok()?;
        match &self.mechanic {
            Mechanic::Finale(fight) => fight.source(death),
            _ => None,
        }
    }

    pub fn take_charge_hits(&mut self) -> Vec<ChargeHit> {
        match &mut self.mechanic {
            Mechanic::Finale(fight) => fight.take_hits(),
            _ => Vec::new(),
        }
    }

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
        let ghulosh = LIBRARY.ghulosh.as_bytes();
        let (phase, mechanic) = if runtime.matches_live_creature_identity(boss, ghulosh) {
            let book = find(LIBRARY.book)?;
            runtime.companion_policy(LIBRARY.deathgaze)?;
            runtime.companion_policy(LIBRARY.concentrated)?;
            let book_home = runtime.read_actor_position(book)?.position();
            let phase = NativePhaseOwner::bind(
                runtime,
                Plan {
                    roles: &*GHULOSH_ROLES,
                    terminal: 1,
                },
                players,
            )?;
            runtime.set_encounter_damage_floor(
                boss,
                Some(health_floor(
                    runtime.companion_policy(LIBRARY.ghulosh)?.maximum_health,
                    LIBRARY.thresholds[0],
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
                    wrath_pending: false,
                    next_beam: 0,
                    reflected_damage_left: 0,
                }),
            )
        } else if runtime.matches_live_creature_identity(boss, OBERON_KEY.as_bytes()) {
            let (phase, fight) = Oberon::bind(runtime, players, boss)?;
            (phase, Mechanic::Oberon(fight))
        } else if [LIBRARY.lokathmor, LIBRARY.mazzinor]
            .into_iter()
            .any(|key| runtime.matches_live_creature_identity(boss, key.as_bytes()))
        {
            let (phase, fight) = FormFight::bind(runtime, boss, players, now, actors)?;
            (phase, Mechanic::Forms(fight))
        } else {
            let mut phase = NativePhaseOwner::bind(
                runtime,
                Plan {
                    roles: &*GORZINDEL_KNOWLEDGE,
                    terminal: 1 << 5,
                },
                players,
            )?;
            for (i, node) in GORZINDEL_KNOWLEDGE.iter().enumerate() {
                let actor = find(node.creature)?;
                phase.attach(runtime, i, actor)?;
            }
            let minion = find(LIBRARY.mean_minion)?;
            let tome = find(LIBRARY.tome)?;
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
                Some(runtime.companion_policy(LIBRARY.gorzindel)?.maximum_health),
            )?;
            (
                phase,
                Mechanic::Gorzindel(Gorzindel {
                    boss,
                    minion,
                    unlock: None,
                    tome: Some(tome),
                    destination,
                    portal: None,
                    chambers: Chambers::default(),
                    return_pos: position(LIBRARY.return_pos),
                }),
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
                    matches!(fight.book, BookCycle::Book(book) | BookCycle::Concentrated(book) if book == actor)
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
                .map(|ms| {
                    ms.saturating_mul(1_000)
                        .saturating_add(LIBRARY.tome_respawn_us)
                })
                .unwrap_or(0);
            let all = (1 << (GORZINDEL_KNOWLEDGE.len() - 1)) - 1;
            if self.phase.progress.dead() & all != all {
                fight.portal = Some(TomePortal { at, until });
                fight.tome = None;
            }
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
        let recorded = self.phase.projected_death(runtime, actor)?;
        if recorded
            && self.phase.progress.completed()
            && let Mechanic::Finale(fight) = &mut self.mechanic
        {
            fight.victory = Some(runtime.borrow_combat_death().projected_death(actor)?.0);
            fight.terminal_messages();
        }
        Ok(recorded)
    }

    /// The tile where Oberon's ward turned a hit away.
    pub fn take_ward(&mut self, runtime: &ChannelRuntimeV1) -> Option<MovementLocalPosition> {
        match &mut self.mechanic {
            Mechanic::Oberon(fight) => fight.take_ward(runtime),
            _ => None,
        }
    }

    pub fn take_announcements(&mut self) -> Vec<&'static str> {
        match &mut self.mechanic {
            Mechanic::Finale(fight) => fight.take_messages(),
            _ => Vec::new(),
        }
    }

    pub fn take_speech(&mut self) -> Option<(ExactActorRef, &'static str)> {
        match &mut self.mechanic {
            Mechanic::Oberon(fight) => fight.take_cue(),
            Mechanic::Ghulosh(fight) => {
                std::mem::take(&mut fight.wrath_pending).then_some((fight.boss, LIBRARY.wrath))
            }
            _ => None,
        }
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

    /// Whether the desk would release the boss for this player of the fight now.
    pub fn desk_waits(
        &self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
    ) -> bool {
        self.phase.current(runtime).is_ok()
            && self.phase.participants.contains(&(player, session))
            && runtime.player_control_facts(player, session).is_ok()
            && position == FormFight::desk()
            && matches!(&self.mechanic, Mechanic::Forms(fight) if fight.waits_for_desk())
    }

    pub fn use_desk(
        &mut self,
        runtime: &ChannelRuntimeV1,
        player: ExactActorRef,
        session: GameSessionId,
        position: MovementLocalPosition,
        applying: bool,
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
        fight.use_desk(applying)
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
            return Ok(now.saturating_sub(cleared) >= EXITS.finale_delay_us);
        }
        Ok(true)
    }

    pub fn exit_position(&self) -> MovementLocalPosition {
        match &self.mechanic {
            Mechanic::Ghulosh(_) => EXITS.ghulosh,
            Mechanic::Gorzindel(_) => EXITS.gorzindel,
            Mechanic::Finale(_) => EXITS.finale,
            Mechanic::Forms(fight) => fight.exit_position(),
            Mechanic::Oberon(_) => EXITS.oberon,
        }
    }

    /// The open portal of the Tome, its end, and the chambers that the next visitor may get, the
    /// best first. With no chamber left it leads nowhere.
    pub fn portal(
        &self,
        now: u64,
    ) -> Option<(MovementLocalPosition, u64, Vec<MovementLocalPosition>)> {
        let Mechanic::Gorzindel(fight) = &self.mechanic else {
            return None;
        };
        let portal = fight.portal.as_ref().filter(|portal| now < portal.until)?;
        let to = fight
            .chambers
            .offers(self.phase.progress.dead())
            .map(|chamber| fight.destination[chamber])
            .collect();
        Some((portal.at, portal.until, to))
    }

    /// Notes who came through the portal. Answers who goes back now, and where to.
    pub fn returning_visitors(
        &mut self,
        players: &[(ExactActorRef, MovementLocalPosition)],
        now: u64,
    ) -> Option<(Vec<ExactActorRef>, MovementLocalPosition)> {
        let Mechanic::Gorzindel(fight) = &mut self.mechanic else {
            return None;
        };
        fight.chambers.note(&fight.destination, players, now);
        let overdue: Vec<_> = fight.chambers.overdue(now).collect();
        (!overdue.is_empty()).then_some((overdue, fight.return_pos))
    }

    /// The chambers of the visitors who are back are free again.
    pub fn visitors_returned(&mut self, back: &[ExactActorRef]) {
        if let Mechanic::Gorzindel(fight) = &mut self.mechanic {
            let visits = &mut fight.chambers.visits;
            visits.retain(|(actor, ..)| !back.contains(actor));
        }
    }

    /// Whether this fight owns a portal, open or not.
    pub fn owns_portal(&self) -> bool {
        matches!(self.mechanic, Mechanic::Gorzindel(_))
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
            Mechanic::Finale(fight) => {
                fight.advance(&mut self.phase, runtime, now, draw, map_admits)
            }
            Mechanic::Forms(fight) => fight.advance(&mut self.phase, runtime, now, map_admits),
            Mechanic::Oberon(fight) => fight.advance(runtime, draw, map_admits),
            Mechanic::Gorzindel(fight) => {
                if let Some(portal) = &mut fight.portal {
                    if portal.until == 0 {
                        portal.until = now.saturating_add(LIBRARY.tome_respawn_us);
                    } else if now >= portal.until {
                        fight.tome = Some(spawn(runtime, LIBRARY.tome, portal.at, &map_admits)?);
                        fight.portal = None;
                    }
                }
                let all_knowledge = (1 << (GORZINDEL_KNOWLEDGE.len() - 1)) - 1;
                if self.phase.progress.dead() == all_knowledge {
                    let due = *fight
                        .unlock
                        .get_or_insert_with(|| now.saturating_add(LIBRARY.knowledge_clear_us));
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
                self.book =
                    BookCycle::Concentrated(spawn(runtime, LIBRARY.concentrated, at, &map_admits)?)
            }
            BookCycle::Respawn(None) => {
                self.book = BookCycle::Respawn(Some(now.saturating_add(LIBRARY.book_respawn_us)))
            }
            BookCycle::Respawn(Some(due)) if now >= due => {
                self.book =
                    BookCycle::Book(spawn(runtime, LIBRARY.book, self.book_home, &map_admits)?)
            }
            _ => {}
        }

        let Some(&threshold) = LIBRARY.thresholds.get(self.threshold) else {
            return Ok(());
        };
        if !self.deathgaze {
            let maximum = runtime.companion_policy(LIBRARY.ghulosh)?.maximum_health;
            let health = runtime
                .live_creature_health(self.boss)
                .ok_or(CarrierError::CreatureTargetMismatch)?;
            if health <= health_floor(maximum, threshold) as u64 {
                self.boss = phase.replace_form(
                    runtime,
                    self.boss,
                    LIBRARY.deathgaze,
                    Some(100),
                    map_admits,
                )?;
                self.deathgaze = true;
                self.reflected_damage_left = if self.threshold + 1 == LIBRARY.thresholds.len() {
                    health
                } else {
                    1
                };
                self.wrath_pending = true;
                self.next_beam = now.saturating_add(LIBRARY.beam_interval_us);
            }
            return Ok(());
        }
        let BookCycle::Concentrated(concentrated) = self.book else {
            return Ok(());
        };
        if now < self.next_beam || !runtime.contains_live_creature(concentrated) {
            return Ok(());
        }
        let from = runtime.read_actor_position(self.boss)?.position();
        let to = runtime.read_actor_position(concentrated)?.position();
        if !beam_hits(from, to) {
            return Ok(());
        }
        if self.reflected_damage_left > LIBRARY.reflected_beam_damage {
            self.reflected_damage_left -= LIBRARY.reflected_beam_damage;
            self.next_beam = now.saturating_add(LIBRARY.beam_interval_us);
            return Ok(());
        }
        let next = self.threshold + 1;
        self.boss = phase.replace_form(
            runtime,
            self.boss,
            LIBRARY.ghulosh,
            LIBRARY.thresholds.get(next).copied(),
            map_admits,
        )?;
        self.deathgaze = false;
        self.threshold = next;
        if next == LIBRARY.thresholds.len() {
            phase.attach(runtime, 0, self.boss)?;
        }
        Ok(())
    }
}

fn beam_hits(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    let dx = from.x.abs_diff(to.x);
    let dy = from.y.abs_diff(to.y);
    from.floor == to.floor
        && ((dx == 0 && (1..=LIBRARY.beam_range).contains(&dy))
            || (dy == 0 && (1..=LIBRARY.beam_range).contains(&dx)))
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

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_gameplay_foundation::foundation::{ChannelId, WorldId};

    /// A reference of its own Channel: the chambers only compare it.
    fn visitor(tag: u8) -> Result<ExactActorRef, String> {
        let id = |n| [n, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, n];
        let world = WorldId::decode(&id(1)).map_err(|error| format!("{error:?}"))?;
        let channel = ChannelId::decode(&id(tag)).map_err(|error| format!("{error:?}"))?;
        Ok(ExactActorRef::transport_fixture(world, channel))
    }

    #[test]
    fn each_visitor_of_the_tome_has_a_chamber_and_ten_seconds() -> Result<(), String> {
        // movements_gorzindel.lua: the first five places, each kept for its visitor.
        let at = |x, y| MovementLocalPosition { x, y, floor: 10 };
        let chambers = [
            at(32687, 32707),
            at(32698, 32715),
            at(32693, 32729),
            at(32681, 32729),
            at(32676, 32715),
        ];
        let middle = at(32687, 32719);
        let (first, second) = (visitor(2)?, visitor(3)?);
        let mut rooms = Chambers::default();
        let offers = |rooms: &Chambers, dead| rooms.offers(dead).collect::<Vec<_>>();
        rooms.note(&chambers, &[(first, middle), (second, middle)], 0);
        assert_eq!(offers(&rooms, 0), [0, 1, 2, 3, 4]);
        // A place whose knowledge is gone comes last.
        assert_eq!(offers(&rooms, 0b00011), [2, 3, 4, 0, 1]);

        rooms.note(&chambers, &[(first, chambers[0]), (second, middle)], 1);
        assert_eq!(offers(&rooms, 0), [1, 2, 3, 4]);
        rooms.note(&chambers, &[(first, chambers[0]), (second, chambers[1])], 5);
        assert_eq!(offers(&rooms, 0), [2, 3, 4]);

        // Each clock runs from its own arrival.
        assert_eq!(rooms.overdue(LIBRARY.tome_respawn_us).count(), 0);
        let due: Vec<_> = rooms.overdue(LIBRARY.tome_respawn_us + 1).collect();
        assert_eq!(due, [first]);
        // One who is no longer in the room frees his place.
        rooms.note(&chambers, &[(second, chambers[1])], 6);
        assert_eq!(offers(&rooms, 0), [0, 2, 3, 4]);
        Ok(())
    }
}
