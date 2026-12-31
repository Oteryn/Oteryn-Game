//! Core part of `gameplay_transport::encounter_phases::boss_room`, moved unchanged from `oteryn-gameplay-dispatch`.

mod cast_hits;
mod step_hit;

mod annex;
use super::grave_danger::Hit;
use super::grave_danger::mix;
use super::grave_danger::relocate;
use super::grave_danger::transform;
use super::stage::Cue;
use super::stage::Player;
use super::stage::SAY;
use super::stage::Stage;
use super::stage::YELL;
use super::*;
use crate::foundation::CommandId;
use crate::foundation::CommandRef;
use crate::foundation::RewardDamageShare;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_entities::carrier::OwnerDamageCommand;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossAction;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossCharge;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossCondition;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossHealth;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossItem;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossKeep;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossMove;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossPlace;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossRefusal;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossRoom;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossRule;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossTool;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::BossWhen;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::MAX_FIGHT_CREATURES;
use oteryn_gameplay_quests::quest::world_callbacks::boss_room::interned;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Weak;

/// A fight whose creatures and timers are all gone cannot be won any more.
const DEAD_END_US: u64 = 30_000_000;

const MAX_DUE: usize = 256;

/// A step that failed, or a creature without a free tile, is tried again after this time.
const AGAIN_US: u64 = 1_000_000;

/// So often a failing step of a paid use is tried before a fight that is over closes anyway.
const MAX_TRIES: u8 = 10;

/// How long a door waits for the cooldown of a player before it asks again.
const DOOR_US: u64 = 30_000_000;

/// How many casts a fight remembers.
const MAX_HEARD: usize = 32;

/// More hits than this between two looks roll no further chance.
const MAX_STRUCK: u64 = 64;

pub type Feedback = Vec<(GameSessionId, &'static str)>;

/// What a boss cooldown is owed for. A generation and a command may have the same number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeSource {
    /// The boss with this actor generation died.
    Kill(u64),
    /// The quest script that this command started. No reward waits for it.
    Script(CommandId),
}

/// The cooldown one player owes for a boss that died.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KillCharge {
    pub session: GameSessionId,
    pub boss: &'static str,
    pub creature: &'static str,
    pub cooldown_s: u32,
    /// The new cooldown takes the place of the one that the entry paid.
    pub replaces: bool,
    /// Names this one charge, together with the boss and the session.
    pub source: ChargeSource,
}

/// A player on an open door, until the player's own turn read the cooldown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoorCall {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub boss: &'static str,
    pub creature: &'static str,
    /// 0 checks the cooldown but starts none.
    pub cooldown_s: u32,
    /// The answer while the cooldown runs, with `{time}` for the time left.
    pub waiting: &'static str,
    /// The moment of the step, which names this one entry.
    pub at_us: u64,
    /// The payment was tried before, so it may be written although its answer was lost.
    pub tried: bool,
    pub key: u64,
    /// The start of the fight behind the door.
    pub fight: u64,
    pub door: usize,
}

/// A call that waits for its answer. A payment that may be written keeps it open.
#[derive(Debug)]
pub struct OpenCall {
    call: DoorCall,
    /// Alive while one settlement of this call runs.
    payer: Weak<()>,
    /// The cooldown goes back, so nobody may pay or go in with this call any more.
    refunding: bool,
}

/// A real item that a hurt creature lost, until the Channel's own task saved it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LostItem {
    pub actor: ExactActorRef,
    pub creature: &'static str,
    pub item: &'static str,
    pub at: MovementLocalPosition,
    /// Names this one loss of the creature.
    pub hit: u64,
}

/// What a fight takes back by itself when its time is over.
#[derive(Debug)]
pub struct Timed {
    until_us: u64,
    step_hit: Option<(PlayerHitKind, u32)>,
    pub at: Position,
    pub item: u16,
    /// The object that stood there before; `None` for an object that the fight dropped.
    pub before: Option<u16>,
}

#[derive(Debug)]
pub struct Member {
    pub actor: ExactActorRef,
    pub creature: &'static str,
    pub at: MovementLocalPosition,
    pub health: i64,
    leaves_at: Option<u64>,
    /// An action of the fight healed it to its full health since the last look.
    filled: bool,
    /// The hits it took until the last look.
    pub hits: u64,
    /// What it lost since the last look while its kind shares its life.
    shed: i64,
    /// What the others of its kind lost and it still has to lose.
    debt: i64,
    /// It came by itself (a summon), so its own master may already hold or free it.
    joined: bool,
}

/// What an item is used on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Creature(ExactActorRef),
    /// The object with this appearance on this tile.
    Object(Position, u16),
}

/// An item that a player wants to use on a creature or an object of the fight.
pub struct ItemOffer<'a> {
    pub player: (ExactActorRef, GameSessionId),
    pub aim: Aim,
    pub item: &'a str,
    pub vocation: Option<&'static str>,
    pub command: CommandRef,
    pub now_us: u64,
}

/// What the fight says to an offered item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAnswer {
    /// The item must be taken; [`RoomFight::settle_item`] then runs the rules.
    Claimed,
    /// The use counts and the player keeps the item.
    Kept,
    Refused(Option<&'static str>),
}

/// An accepted item use whose item is being taken. It has no time limit: only the durable
/// answer frees its place (see [`super::paid_uses`]).
#[derive(Debug)]
pub struct Claim {
    pub command: CommandRef,
    rule: usize,
    pub at: MovementLocalPosition,
}

#[derive(Debug)]
pub enum Event {
    /// The begin, with the tile of the hurt creature that caused it.
    Start(Option<MovementLocalPosition>),
    Death(&'static str, MovementLocalPosition),
    /// The creatures of this rule are all gone, or there again.
    Presence(usize),
    /// The time of this mark ran out.
    Faded(String),
    /// The last object of this rule was used, or an item on its creature. `true`: an item
    /// was taken for it, so nothing may drop it.
    Used(usize, MovementLocalPosition, bool),
    Health {
        creature: &'static str,
        at: MovementLocalPosition,
        health: i64,
        maximum: i64,
        lost: i64,
        moved: bool,
        healed: bool,
        /// The hits since the last look.
        struck: u64,
    },
    /// This creature cast this ability here.
    Cast(&'static str, String, MovementLocalPosition),
}

#[derive(Debug, Default)]
pub struct RuleState {
    cast_hits: Vec<(ExactActorRef, u64)>,
    fired: bool,
    deaths: u16,
    pub lost: i64,
    used: BTreeSet<Position>,
    /// One of the watched creatures was alive at the last look.
    present: bool,
}

#[derive(Debug)]
pub struct Due {
    rule: usize,
    at_us: u64,
    /// Further runs; `None` has no end.
    pub left: Option<u16>,
    pub place: Option<MovementLocalPosition>,
    /// The actions of this run that are done; the run goes on after them.
    done: usize,
    /// How often the next action failed.
    tries: u8,
    /// An item was taken for this run, which did not end yet.
    paid: bool,
    /// Names this one run, so it can wait for the creatures that it brings.
    pub run: u64,
}

/// What still waits for a free tile.
#[derive(Clone, Debug)]
pub enum Late {
    Birth {
        creature: &'static str,
        health: BossHealth,
        tile: MovementLocalPosition,
        reach: i32,
        leaves_at: Option<u64>,
        effect: u16,
        /// The run that waits for this creature.
        run: u64,
    },
    Move(ExactActorRef, MovementLocalPosition, u64),
}

/// What came of a creature that a rule brings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    Here,
    /// Every tile is taken; the creature comes when one is free.
    Late,
    Nowhere,
}

#[derive(Debug)]
pub struct RoomFight {
    seals: annex::Seals,
    pub room: BossRoom,
    pub rules: Vec<BossRule>,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    pub players: Vec<(ExactActorRef, GameSessionId)>,
    pub members: Vec<Member>,
    /// Creatures of the win list that died; their kills settle after the death.
    fallen: Vec<ExactActorRef>,
    deaths: BTreeMap<&'static str, u16>,
    saved: BTreeMap<&'static str, i64>,
    states: Vec<RuleState>,
    /// Each mark and its end.
    marks: BTreeMap<String, u64>,
    counters: BTreeMap<String, u16>,
    pub claims: Vec<Claim>,
    /// The centre and the reach of each area, for a fight whose creatures join by themselves.
    watch: Vec<(MovementLocalPosition, u16)>,
    due: Vec<Due>,
    pub late: Vec<Late>,
    late_at: u64,
    events: Vec<Event>,
    /// The boss room of a row with doors.
    hall: [Position; 2],
    born: u64,
    timed: Vec<Timed>,
    last_step_hit: BTreeMap<GameSessionId, u64>,
    /// Players on a door that still wait for their answer, and until when.
    asked: Vec<(GameSessionId, u64)>,
    pub calls: Vec<DoorCall>,
    lost_items: Vec<LostItem>,
    deadline: u64,
    empty_since: Option<u64>,
    pub won: bool,
    /// Only the lethal turn that completed the win list can supply room credit.
    pub source: String,
    pub(super) victory: Option<crate::foundation::CreatureDeathOccurrenceKey>,
    /// The tile of the open portal.
    portal_open: Option<MovementLocalPosition>,
    /// Where the creature fell whose death won the fight.
    won_at: Option<MovementLocalPosition>,
    swapped: Vec<(Position, u16, u16)>,
    pub placed: BTreeSet<(Position, u16)>,
    /// The creatures that lose health together.
    shared: BTreeSet<&'static str>,
    /// The last casts that the fight heard, so a repeated turn tells none twice.
    heard: std::collections::VecDeque<String>,
    sequence: u64,
    /// The last named run of a rule.
    pub runs: u64,
    pub hits: Vec<Hit>,
    pub cues: Vec<Cue>,
}

impl RoomFight {
    pub fn bind(
        runtime: &mut ChannelRuntimeV1,
        encounter: &Encounter,
        room: &BossRoom,
        (actors, players): (&[ExactActorRef], &[(ExactActorRef, GameSessionId)]),
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        let fight = room.current().ok_or(CarrierError::PlanConflict)?;
        if actors.len() != encounter.monsters.len() {
            return Err(CarrierError::PlanConflict);
        }
        for action in fight.rules.iter().flat_map(|rule| &rule.actions) {
            // A fight whose later creature has no profile must not start at all.
            for creature in action.brings() {
                runtime.companion_policy(creature)?;
            }
        }
        let members = actors
            .iter()
            .zip(&encounter.monsters)
            .map(|(&actor, monster)| {
                Ok(Member {
                    actor,
                    creature: interned(&monster.creature),
                    at: super::opposed_forces::local(monster.position),
                    health: runtime.companion_snapshot(actor)?.health,
                    leaves_at: None,
                    filled: false,
                    hits: runtime.creature_damage_clock(actor).unwrap_or(0),
                    shed: 0,
                    debt: 0,
                    joined: false,
                })
            })
            .collect::<Result<_, CarrierError>>()?;
        let watch = if fight.joins.is_empty() {
            Vec::new()
        } else {
            encounter.areas().map(centre).collect()
        };
        Ok(Self {
            seals: annex::Seals::default(),
            rules: fight.rules.clone(),
            states: fight.rules.iter().map(|_| RuleState::default()).collect(),
            room: room.clone(),
            scope: runtime.encounter_owner_scope(),
            players: players.to_vec(),
            members,
            fallen: Vec::new(),
            deaths: BTreeMap::new(),
            saved: BTreeMap::new(),
            marks: BTreeMap::new(),
            counters: BTreeMap::new(),
            claims: Vec::new(),
            watch,
            due: Vec::new(),
            late: Vec::new(),
            late_at: 0,
            events: vec![Event::Start(None)],
            hall: [encounter.room_min, encounter.room_max],
            born: now_us,
            timed: Vec::new(),
            last_step_hit: BTreeMap::new(),
            asked: Vec::new(),
            calls: Vec::new(),
            lost_items: Vec::new(),
            deadline: now_us.saturating_add(u64::from(room.limit_ms) * 1_000),
            empty_since: None,
            won: false,
            source: String::new(),
            victory: None,
            portal_open: None,
            won_at: None,
            swapped: Vec::new(),
            placed: BTreeSet::new(),
            shared: BTreeSet::new(),
            heard: std::collections::VecDeque::new(),
            sequence: now_us,
            runs: 0,
            hits: Vec::new(),
            cues: Vec::new(),
        })
    }

    pub fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == self.scope
    }

    pub fn contains(&self, actor: ExactActorRef) -> bool {
        self.members.iter().any(|member| member.actor == actor)
    }

    pub fn is_terminal(&self, actor: ExactActorRef) -> bool {
        self.fallen.contains(&actor)
            || self
                .members
                .iter()
                .any(|member| member.actor == actor && self.wins(member.creature))
    }

    fn wins(&self, creature: &str) -> bool {
        self.room
            .current()
            .is_some_and(|fight| fight.win.iter().any(|win| win.names(creature)))
    }

    pub fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        if !self.is_current(runtime) {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        Ok(self.won.then_some(self.players.as_slice()))
    }

    pub(super) fn record_death(
        &mut self,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        now_us: u64,
        death: crate::foundation::CreatureDeathOccurrenceKey,
    ) -> bool {
        let eligible = !self.won && now_us < self.deadline;
        let won = self.projected_death(actor, at, now_us);
        if eligible && won {
            self.victory = Some(death);
        }
        won
    }

    /// Record one death of the fight; `true` once the fight is won.
    pub fn projected_death(
        &mut self,
        actor: ExactActorRef,
        at: MovementLocalPosition,
        now_us: u64,
    ) -> bool {
        let Some(index) = self.members.iter().position(|member| member.actor == actor) else {
            return self.won;
        };
        let creature = self.members.remove(index).creature;
        let deaths = self.deaths.entry(creature).or_default();
        *deaths = deaths.saturating_add(1);
        if self.wins(creature) {
            self.fallen.push(actor);
        }
        let done = self.room.current().is_some_and(|fight| {
            fight.win.iter().all(|win| {
                let deaths = self
                    .deaths
                    .iter()
                    .filter(|(creature, _)| win.names(creature))
                    .fold(0_u16, |sum, (_, deaths)| sum.saturating_add(*deaths));
                deaths >= u16::from(win.deaths)
            })
        });
        if done && !self.won {
            self.won = true;
            self.won_at = Some(at);
            // Nothing planned before the victory still happens, except what an item paid for;
            // the last death may start its own rules.
            self.due.retain(|due| due.paid);
            self.late.clear();
            self.events
                .retain(|event| matches!(event, Event::Used(_, _, true)));
            let leave_by = now_us.saturating_add(u64::from(self.room.after_kill_ms) * 1_000);
            if !self.room.open {
                self.deadline = leave_by;
            } else if self.room.doors.is_empty() {
                // Without a door nobody else comes in for this fight, so it only may end sooner.
                self.deadline = self.deadline.min(leave_by);
            }
        }
        self.events.push(Event::Death(creature, at));
        self.won
    }

    /// Whether this player may act in the fight; an open room takes everybody.
    fn takes(&self, player: (ExactActorRef, GameSessionId)) -> bool {
        self.room.open || self.players.contains(&player)
    }

    /// The first players of an open fight saw this creature die just before it began.
    pub fn begin_with_death(&mut self, creature: &'static str, at: MovementLocalPosition) {
        self.events.push(Event::Death(creature, at));
    }

    /// A creature was hurt on this tile, which began the fight.
    pub fn begin_at(&mut self, at: MovementLocalPosition) {
        self.events = vec![Event::Start(Some(at))];
    }

    /// The cooldowns that this death of a boss writes: for everyone who damaged it, or for
    /// the players `present` in the boss room. The Channel bounds their number, and each one's
    /// own turn writes his charge, so nobody waits for the others.
    pub fn kill_charges(
        &self,
        target: ExactActorRef,
        shares: &[RewardDamageShare],
        present: &[(ExactActorRef, GameSessionId)],
    ) -> Vec<KillCharge> {
        let Some(fight) = self.room.current() else {
            return Vec::new();
        };
        let everyone = self.room.charge == BossCharge::Room;
        let cooldown_s = match (self.room.charge, self.room.kill_cooldown_s) {
            (BossCharge::Entry, None) => return Vec::new(),
            (BossCharge::Entry, Some(after)) => after,
            (BossCharge::Kill | BossCharge::Room, _) => self.room.cooldown_s,
        };
        if !self.won || self.fallen.last() != Some(&target) {
            return Vec::new();
        }
        let owing = if everyone {
            present
        } else {
            self.players.as_slice()
        };
        owing
            .iter()
            .filter(|player| everyone || shares.iter().any(|share| share.session == Some(player.1)))
            .map(|player| KillCharge {
                session: player.1,
                boss: interned(&fight.boss_key),
                creature: interned(&fight.boss),
                cooldown_s,
                replaces: self.room.kill_cooldown_s.is_some(),
                source: ChargeSource::Kill(target.actor_local_generation()),
            })
            .collect()
    }

    /// A player of this fight used an object of the room.
    pub fn use_object(
        &mut self,
        player: (ExactActorRef, GameSessionId),
        at: Position,
        appearance: u16,
    ) -> bool {
        if self.won || !self.takes(player) {
            return false;
        }
        let mut answered = false;
        for index in 0..self.rules.len() {
            let (BossWhen::Used { positions, item }, state) =
                (&self.rules[index].when, &mut self.states[index])
            else {
                continue;
            };
            if state.fired || *item != appearance || !positions.contains(&at) {
                continue;
            }
            answered |= state.used.insert(at);
            if state.used.len() == positions.len() {
                state.fired = true;
                self.events
                    .push(Event::Used(index, super::opposed_forces::local(at), false));
            }
        }
        answered
    }

    /// The living creature with this identity and the items that this player may use on it.
    fn wanted_items(
        &self,
        player: (ExactActorRef, GameSessionId),
        target: EntityRef,
    ) -> Option<(ExactActorRef, Vec<&'static str>)> {
        if self.won || !self.takes(player) {
            return None;
        }
        let member = self.members.iter().find(|member| {
            member.actor.placement_identity() == target.identity
                && member.actor.actor_local_generation() == target.generation
        })?;
        let items: Vec<_> = self
            .rules
            .iter()
            .filter_map(|rule| match &rule.when {
                BossWhen::UsedOn {
                    creature, tools, ..
                } if creature == member.creature => Some(tools),
                _ => None,
            })
            .flatten()
            .map(|tool| interned(&tool.item))
            .collect();
        (!items.is_empty()).then_some((member.actor, items))
    }

    /// Check an item against the rules of the creature it is used on. A claim keeps the
    /// place of the use while the item is taken; `None` is no use of this fight.
    pub fn offer_item(
        &mut self,
        runtime: &ChannelRuntimeV1,
        stage: &Stage<'_>,
        offer: &ItemOffer<'_>,
    ) -> Option<ItemAnswer> {
        if !self.takes(offer.player) {
            return None;
        }
        if self
            .claims
            .iter()
            .any(|claim| claim.command == offer.command)
        {
            return Some(ItemAnswer::Claimed);
        }
        let mut refused = None;
        for wanted in self.wanted_by(offer) {
            match self.answer_item(runtime, stage, offer, &wanted) {
                refusal @ ItemAnswer::Refused(_) => refused = refused.or(Some(refusal)),
                ItemAnswer::Kept => {
                    self.events.push(Event::Used(wanted.rule, wanted.at, false));
                    return Some(ItemAnswer::Kept);
                }
                ItemAnswer::Claimed => {
                    self.claims.push(Claim {
                        command: offer.command,
                        rule: wanted.rule,
                        at: wanted.at,
                    });
                    return Some(ItemAnswer::Claimed);
                }
            }
        }
        refused
    }

    /// Every rule that this offer matches, in the order of the row. Rules may differ only in
    /// their refusals, so the first one that takes the item answers.
    fn wanted_by(&self, offer: &ItemOffer<'_>) -> Vec<Wanted> {
        match offer.aim {
            Aim::Creature(actor) => {
                let Some(member) = self.members.iter().find(|member| member.actor == actor) else {
                    return Vec::new();
                };
                let (creature, at) = (member.creature, member.at);
                self.rules
                    .iter()
                    .enumerate()
                    .filter_map(|(index, rule)| match &rule.when {
                        BossWhen::UsedOn {
                            creature: wanted,
                            tools,
                            refusals,
                            wrong_vocation,
                        } if wanted == creature => tools
                            .iter()
                            .find(|tool| tool.item == offer.item)
                            .map(|tool| Wanted {
                                rule: index,
                                at,
                                refusals: refusals.clone(),
                                keep: BossKeep::Never,
                                misfit: (!vocation_fits(tool, offer.vocation))
                                    .then(|| wrong_vocation.as_deref().map(interned)),
                            }),
                        _ => None,
                    })
                    .collect()
            }
            Aim::Object(at, appearance) => self
                .rules
                .iter()
                .enumerate()
                .filter_map(|(index, rule)| match &rule.when {
                    BossWhen::UsedAt {
                        positions,
                        object,
                        item,
                        keep,
                        refusals,
                    } if *object == appearance && item == offer.item && positions.contains(&at) => {
                        Some(Wanted {
                            rule: index,
                            at: super::opposed_forces::local(at),
                            refusals: refusals.clone(),
                            keep: keep.clone(),
                            misfit: None,
                        })
                    }
                    _ => None,
                })
                .collect(),
        }
    }

    /// What one matching rule says to the offer.
    fn answer_item(
        &self,
        runtime: &ChannelRuntimeV1,
        stage: &Stage<'_>,
        offer: &ItemOffer<'_>,
        wanted: &Wanted,
    ) -> ItemAnswer {
        let (at, now) = (wanted.at, offer.now_us);
        if let Some(refusal) = wanted
            .refusals
            .iter()
            .find(|refusal| self.met(runtime, stage, (at, now), &refusal.when))
        {
            return ItemAnswer::Refused(Some(interned(&refusal.text)));
        }
        if let Some(words) = wanted.misfit {
            return ItemAnswer::Refused(words);
        }
        // After its time a fight only waits for the uses that it already accepted.
        if self.won || now >= self.deadline || self.claims.len() >= MAX_DUE {
            return ItemAnswer::Refused(None);
        }
        let kept = match &wanted.keep {
            BossKeep::Never => false,
            BossKeep::Always => true,
            BossKeep::While(condition) => self.met(runtime, stage, (at, now), condition),
            BossKeep::Unless(condition) => !self.met(runtime, stage, (at, now), condition),
        };
        if kept {
            // A payment that still runs decides what the next use is, so that one waits.
            let depends = matches!(wanted.keep, BossKeep::While(_) | BossKeep::Unless(_));
            if self.events.len() >= MAX_DUE || (depends && !self.claims.is_empty()) {
                return ItemAnswer::Refused(None);
            }
            return ItemAnswer::Kept;
        }
        ItemAnswer::Claimed
    }

    /// Whether a condition holds for a new use. Uses that are accepted but did not run yet
    /// count, so two players cannot both use the last step of a counter.
    fn met(
        &self,
        runtime: &ChannelRuntimeV1,
        stage: &Stage<'_>,
        (at, now_us): (MovementLocalPosition, u64),
        condition: &BossCondition,
    ) -> bool {
        match condition {
            BossCondition::Counter { counter, min, max } => {
                let claimed = self.claims.iter().map(|claim| (claim.rule, 0));
                let used = self.events.iter().filter_map(|event| match event {
                    Event::Used(rule, ..) => Some((*rule, 0)),
                    _ => None,
                });
                let due = self.due.iter().map(|due| (due.rule, due.done));
                let waiting = claimed
                    .chain(used)
                    .chain(due)
                    .map(|(rule, done)| i64::from(self.step_of(rule, done, counter)))
                    .fold(0, i64::saturating_add);
                let value = i64::from(self.counter(counter))
                    .saturating_add(waiting)
                    .max(0);
                (i64::from(*min)..=i64::from(*max)).contains(&value)
            }
            other => self.holds(runtime, stage, (Some(at), now_us), other),
        }
    }

    /// How far one use of an item moves the counter. Rules with the same trigger answer the
    /// same use, so only the first one of them speaks for it.
    fn step_of(&self, index: usize, done: usize, counter: &str) -> i16 {
        let Some(rule) = self.rules.get(index) else {
            return 0;
        };
        let item = matches!(rule.when, BossWhen::UsedOn { .. } | BossWhen::UsedAt { .. });
        if !item || self.rules[..index].iter().any(|r| r.when == rule.when) {
            return 0;
        }
        let step = rule
            .actions
            .iter()
            .skip(done)
            .find_map(|action| match action {
                BossAction::Count { counter: of, by } if of == counter => Some(*by),
                _ => None,
            });
        step.unwrap_or(0)
    }

    /// Whether this offer is for a rule of the fight.
    fn answers(&self, offer: &ItemOffer<'_>) -> bool {
        match offer.aim {
            Aim::Creature(actor) => self.contains(actor),
            Aim::Object(at, appearance) => self.rules.iter().any(|rule| {
                matches!(&rule.when, BossWhen::UsedAt { positions, object, item, .. }
                    if *object == appearance && item == offer.item && positions.contains(&at))
            }),
        }
    }

    /// The item of this claim was taken, or was not. `true` if the fight still knew it. A
    /// taken item has its effect also when the fight was won meanwhile.
    pub fn settle_item(&mut self, command: CommandRef, taken: bool) -> bool {
        let Some(index) = self
            .claims
            .iter()
            .position(|claim| claim.command == command)
        else {
            return false;
        };
        let claim = self.claims.remove(index);
        if taken {
            self.events.push(Event::Used(claim.rule, claim.at, true));
        }
        true
    }

    pub fn counter(&self, counter: &str) -> u16 {
        self.counters.get(counter).copied().unwrap_or(0)
    }

    pub fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        now_us: u64,
        feedback: &mut Feedback,
    ) -> Result<bool, CarrierError> {
        if self.asleep(stage, now_us) {
            return Ok(true);
        }
        let players = stage.players(runtime)?;
        self.join(runtime, stage)?;
        self.observe(runtime, now_us);
        self.share_losses(runtime, now_us);
        let idle = !self.won && self.members.is_empty() && !self.is_busy();
        if idle {
            self.empty_since.get_or_insert(now_us);
        } else {
            self.empty_since = None;
        }
        let dead_end = self
            .empty_since
            .is_some_and(|since| now_us >= since.saturating_add(DEAD_END_US));
        // An open room keeps its hour: anybody may still come in.
        let deserted = !self.room.open && (players.is_empty() || dead_end);
        // The death of the boss in the last moment still gets its rules, which may give more time.
        let last_death = self.won
            && self
                .events
                .iter()
                .any(|event| matches!(event, Event::Death(..)));
        let over = (now_us >= self.deadline && !last_death) || deserted;
        if over && !self.owes_an_effect() {
            return self.close(runtime, stage, &players, feedback);
        }
        self.leave_due(runtime, now_us);
        self.open_portal(runtime, stage, &players)?;
        self.expire(now_us);
        if !over {
            self.ask_at_doors(runtime, stage, (&players, now_us), feedback)?;
        }
        self.fade_marks(now_us);
        self.update_seals(&players);
        self.schedule(stage, now_us);
        if over {
            // Only the paid effects keep this fight open, so they do not wait for their time.
            for due in self.due.iter_mut().filter(|due| due.paid && due.tries == 0) {
                due.at_us = due.at_us.min(now_us);
            }
        }
        self.bring_late(runtime, stage, &players, now_us, feedback);
        self.run_due(runtime, stage, &players, now_us, feedback);
        self.watch_presence(&players);
        Ok(true)
    }

    /// Whether an item use is still open here: its answer is missing, or its effect did not
    /// run yet. Such a fight does not close, so a taken item always has its effect. A run that
    /// only waits for the tile of a creature keeps no fight open: the creature would go with it.
    /// A step that fails again and again does not keep it open for good either.
    fn owes_an_effect(&self) -> bool {
        !self.claims.is_empty()
            || self
                .due
                .iter()
                .any(|due| due.paid && due.tries < MAX_TRIES && !self.waits_for_a_tile(due.run))
            || self
                .events
                .iter()
                .any(|event| matches!(event, Event::Used(_, _, true)))
    }

    /// Whether something still happens by itself.
    fn is_busy(&self) -> bool {
        !(self.due.is_empty() && self.events.is_empty() && self.late.is_empty())
    }

    /// An open fight that only waits for the next use costs no look at its players.
    fn asleep(&self, stage: &Stage<'_>, now_us: u64) -> bool {
        self.room.open
            && !self.won
            && now_us < self.deadline
            && self.watch.is_empty()
            && self.members.is_empty()
            && !self.is_busy()
            && self.marks.is_empty()
            && self.timed.is_empty()
            && self.asked.is_empty()
            && self.states.iter().all(|state| !state.present)
            && !self.room.doors.iter().any(|door| {
                let at = super::opposed_forces::local(door.at);
                holds_item(stage, &self.placed, at, door.item)
            })
    }

    /// Take back what was only there for a time.
    fn expire(&mut self, now_us: u64) {
        let (over, runs): (Vec<_>, Vec<_>) = std::mem::take(&mut self.timed)
            .into_iter()
            .partition(|timed| now_us >= timed.until_us);
        self.timed = runs;
        for timed in over {
            match timed.before {
                None => self.take(timed.at, timed.item),
                Some(before) => {
                    if let Some(index) = self
                        .swapped
                        .iter()
                        .position(|entry| entry.0 == timed.at && entry.2 == timed.item)
                    {
                        self.turn_object(timed.at, timed.item, before);
                        if self.swapped[index].1 == before {
                            self.swapped.remove(index);
                        }
                    }
                }
            }
        }
    }

    /// Note who stands on an open door. The cooldown is a durable fact, so the player's own
    /// turn reads it and [`Self::answer_door`] then moves the player.
    fn ask_at_doors(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        (players, now_us): (&[Player], u64),
        feedback: &mut Feedback,
    ) -> Result<(), CarrierError> {
        self.asked.retain(|(_, until)| now_us < *until);
        let Some((boss, creature)) = self
            .room
            .current()
            .map(|fight| (interned(&fight.boss_key), interned(&fight.boss)))
        else {
            return Ok(());
        };
        for door in 0..self.room.doors.len() {
            let row = &self.room.doors[door];
            let at = super::opposed_forces::local(row.at);
            if !holds_item(stage, &self.placed, at, row.item) {
                continue;
            }
            let refusal = row
                .refusals
                .iter()
                .find(|refusal| self.holds(runtime, stage, (Some(at), now_us), &refusal.when))
                .map(|refusal| interned(&refusal.text));
            let back = super::opposed_forces::local(row.back);
            let waiting = interned(&row.waiting);
            for player in players.iter().filter(|player| player.1.position() == at) {
                let Some(session) = player.2 else { continue };
                if let Some(text) = refusal {
                    (stage.eject)(runtime, vec![*player], back)?;
                    feedback.push((session, text));
                    continue;
                }
                if self.asked.iter().any(|asked| asked.0 == session) || self.calls.len() >= MAX_DUE
                {
                    continue;
                }
                self.asked.push((session, now_us.saturating_add(DOOR_US)));
                self.calls.push(DoorCall {
                    actor: player.0,
                    session,
                    boss,
                    creature,
                    cooldown_s: match self.room.charge {
                        BossCharge::Entry => self.room.cooldown_s,
                        BossCharge::Kill | BossCharge::Room => 0,
                    },
                    waiting,
                    at_us: now_us,
                    tried: false,
                    key: 0,
                    fight: self.born,
                    door,
                });
            }
        }
        Ok(())
    }

    /// The calls of this tick, for the fight with this key.
    pub fn take_calls(&mut self, key: u64) -> Vec<DoorCall> {
        let mut calls = std::mem::take(&mut self.calls);
        for call in &mut calls {
            call.key = key;
        }
        calls
    }

    /// The items that the creatures of this fight lost since the last call.
    pub fn take_lost_items(&mut self) -> Vec<LostItem> {
        std::mem::take(&mut self.lost_items)
    }

    /// Bring an admitted player through the door, or send a refused one back. The words of
    /// the welcome come back for a player who went in.
    pub fn answer_door(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        call: &DoorCall,
        admitted: bool,
    ) -> Result<Option<Option<&'static str>>, CarrierError> {
        self.asked.retain(|asked| asked.0 != call.session);
        let Some(door) = self.room.doors.get(call.door) else {
            return Ok(None);
        };
        let Some(player) = stage
            .players(runtime)?
            .into_iter()
            .find(|player| player.0 == call.actor && player.2 == Some(call.session))
        else {
            return Ok(None);
        };
        if !admitted {
            if player.1.position() == super::opposed_forces::local(door.at) {
                let back = super::opposed_forces::local(door.back);
                (stage.eject)(runtime, vec![player], back)?;
            }
            return Ok(None);
        }
        // The cooldown is paid: the player goes in from wherever the step led meanwhile.
        (stage.eject)(runtime, vec![player], super::opposed_forces::local(door.to))?;
        let welcome = door.welcome.as_deref().map(interned);
        let member = (call.actor, call.session);
        if !self.players.contains(&member) {
            self.players.push(member);
        }
        Ok(Some(welcome))
    }

    /// Whether the player of this call still stands before the door, so a cooldown may be
    /// charged. The door must still be open to him, as it was when he stepped on it. A call
    /// that ends here is asked again by the next step.
    pub fn waits_at_door(
        &mut self,
        runtime: &ChannelRuntimeV1,
        stage: &Stage<'_>,
        (call, now_us): (&DoorCall, u64),
    ) -> Result<bool, CarrierError> {
        let open = self.room.doors.get(call.door).and_then(|door| {
            let at = super::opposed_forces::local(door.at);
            let open = now_us < self.deadline
                && holds_item(stage, &self.placed, at, door.item)
                && !door
                    .refusals
                    .iter()
                    .any(|refusal| self.holds(runtime, stage, (Some(at), now_us), &refusal.when));
            open.then_some(at)
        });
        let waits = match open {
            Some(at) => stage.players(runtime)?.iter().any(|player| {
                player.0 == call.actor
                    && player.2 == Some(call.session)
                    && player.1.position() == at
            }),
            None => false,
        };
        if !waits {
            self.asked.retain(|asked| asked.0 != call.session);
        }
        Ok(waits)
    }

    /// Send the players of the boss room to the exit with these words.
    fn dismiss(
        &self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        words: Option<&str>,
        feedback: &mut Feedback,
    ) -> Result<(), CarrierError> {
        let [min, max] = self.hall;
        let inside: Vec<_> = stage
            .players(runtime)?
            .into_iter()
            .filter(|player| !self.room.open || between(player.1.position(), min, max))
            .collect();
        if inside.is_empty() {
            return Ok(());
        }
        let sessions: Vec<_> = inside.iter().filter_map(|player| player.2).collect();
        (stage.eject)(
            runtime,
            inside,
            super::opposed_forces::local(self.room.exit),
        )?;
        if let Some(words) = words {
            let words = interned(words);
            feedback.extend(sessions.into_iter().map(|session| (session, words)));
        }
        Ok(())
    }

    /// Take away an object that the fight put on this tile.
    pub fn take(&mut self, at: Position, item: u16) {
        if self.placed.remove(&(at, item)) {
            self.cues.push(Cue::Item {
                at: super::opposed_forces::local(at),
                appearance: item,
                remove: true,
            });
        }
    }

    fn put(&mut self, at: Position, item: u16) {
        if self.placed.insert((at, item)) {
            self.cues.push(Cue::Item {
                at: super::opposed_forces::local(at),
                appearance: item,
                remove: false,
            });
        }
    }

    /// Whether the tile holds this object of the map now, after the turns of the fight.
    fn stands(&self, stage: &Stage<'_>, at: Position, item: u16) -> bool {
        match self.swapped.iter().find(|entry| entry.0 == at) {
            Some(entry) => entry.2 == item,
            None => holds_item(stage, &self.placed, super::opposed_forces::local(at), item),
        }
    }

    fn turn_object(&mut self, at: Position, from: u16, to: u16) {
        // Remember the first look, so the end of the fight restores it once.
        match self.swapped.iter_mut().find(|entry| entry.0 == at) {
            Some(entry) => entry.2 = to,
            None => self.swapped.push((at, from, to)),
        }
        self.cues.push(swap(at, from, to));
    }

    fn fade_marks(&mut self, now_us: u64) {
        let events = &mut self.events;
        self.marks.retain(|mark, end| {
            let runs = now_us < *end;
            if !runs {
                events.push(Event::Faded(mark.clone()));
            }
            runs
        });
    }

    fn watch_presence(&mut self, players: &[Player]) {
        for (index, (rule, state)) in self.rules.iter().zip(&mut self.states).enumerate() {
            let (creatures, wanted) = match &rule.when {
                BossWhen::Cleared { creatures } => (creatures, false),
                BossWhen::Appears { creatures } => (creatures, true),
                _ => continue,
            };
            // A creature that waits for a tile is not there yet, and is not gone either.
            let named = |creature: &'static str| creatures.iter().any(|name| name == creature);
            // A cleared annex wave starts its return timer once the party regroups.
            let occupied = !wanted
                && self.room.current().is_some_and(|fight| {
                    fight.annexes.iter().any(|room| {
                        creatures.contains(&room.guardian)
                            && players
                                .iter()
                                .any(|(_, at, _)| between(at.position(), room.min, room.max))
                    })
                });
            let living = occupied
                || self.members.iter().any(|member| named(member.creature))
                || (!wanted && self.late.iter().filter_map(Late::creature).any(named));
            if state.present != living && living == wanted {
                self.events.push(Event::Presence(index));
            }
            state.present = living;
        }
    }

    /// Every end: the players leave, the creatures go, the objects turn back.
    fn close(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
        feedback: &mut Feedback,
    ) -> Result<bool, CarrierError> {
        let leave = !self.room.open || !self.room.doors.is_empty();
        if !players.is_empty() && leave {
            // The winners of a lever fight leave without a word.
            let words = self
                .room
                .farewell
                .as_deref()
                .filter(|_| self.room.open || !self.won);
            self.dismiss(runtime, stage, words, feedback)?;
        }
        while let Some(member) = self.members.last() {
            if runtime.contains_live_creature(member.actor) {
                let removed = runtime.remove_encounter_actor(member.actor);
                if !member.joined {
                    removed?;
                }
            }
            self.members.pop();
        }
        for (at, from, to) in std::mem::take(&mut self.swapped) {
            self.cues.push(swap(at, to, from));
        }
        for (at, appearance) in std::mem::take(&mut self.placed) {
            self.cues.push(Cue::Item {
                at: super::opposed_forces::local(at),
                appearance,
                remove: true,
            });
        }
        if let Some(at) = self.portal_open.take()
            && let Some(portal) = self.room.current().and_then(|fight| fight.portal)
        {
            self.cues.push(Cue::Item {
                at,
                appearance: portal.item,
                remove: true,
            });
        }
        Ok(false)
    }

    /// The server's own creature scripts gave birth to `born`, in place of `replaced`.
    /// The ones that the row expects join the fight.
    pub fn adopt(
        &mut self,
        runtime: &ChannelRuntimeV1,
        inside: impl Fn(MovementLocalPosition) -> bool,
        replaced: Option<ExactActorRef>,
        born: &[ExactActorRef],
    ) {
        if let Some(gone) = replaced {
            self.members.retain(|member| member.actor != gone);
        }
        let Some(fight) = self.room.current() else {
            return;
        };
        for &actor in born {
            enlist(
                &mut self.members,
                runtime,
                actor,
                &inside,
                (&fight.native, false),
            );
        }
    }

    /// Take in the creatures that came by themselves and stand in the room now. The look
    /// costs what stands around the room.
    fn join(&mut self, runtime: &ChannelRuntimeV1, stage: &Stage<'_>) -> Result<(), CarrierError> {
        let Some(fight) = self.room.current() else {
            return Ok(());
        };
        for &(centre, reach) in &self.watch {
            for (actor, _, session) in runtime.positioned_actors_near(centre, reach)?.iter() {
                if session.is_none() {
                    enlist(
                        &mut self.members,
                        runtime,
                        *actor,
                        stage.inside,
                        (&fight.joins, true),
                    );
                }
            }
        }
        Ok(())
    }

    /// Follow each creature: its tile, its form, the health it lost, and a death that no
    /// kill projected. A creature that is no longer there left without a death.
    fn observe(&mut self, runtime: &ChannelRuntimeV1, now_us: u64) {
        let mut gone = Vec::new();
        self.members
            .retain(|member| runtime.companion_snapshot(member.actor).is_ok());
        for member in &mut self.members {
            let snapshot = runtime
                .companion_snapshot(member.actor)
                .ok()
                .filter(|snapshot| snapshot.health > 0);
            let Some(snapshot) = snapshot else {
                gone.push((member.actor, member.at));
                continue;
            };
            let moved = std::mem::replace(&mut member.at, snapshot.position) != snapshot.position;
            if snapshot.state.policy.definition_key != member.creature {
                // One of the creature's own powers changed its form.
                member.creature = interned(&snapshot.state.policy.definition_key);
                member.health = snapshot.health;
            }
            let healed = std::mem::take(&mut member.filled)
                || member.health < snapshot.health && snapshot.health == snapshot.maximum_health;
            let lost = (member.health - snapshot.health).max(0);
            member.health = snapshot.health;
            if self.shared.contains(member.creature) {
                member.shed = member.shed.saturating_add(lost);
            }
            let hits = runtime.creature_damage_clock(member.actor).unwrap_or(0);
            let struck = hits.saturating_sub(std::mem::replace(&mut member.hits, hits));
            self.events.push(Event::Health {
                creature: member.creature,
                at: member.at,
                health: snapshot.health,
                maximum: snapshot.maximum_health,
                lost,
                moved,
                healed,
                struck,
            });
        }
        for (actor, at) in gone {
            self.projected_death(actor, at, now_us);
        }
    }

    /// Take from each creature of a shared life what the others of its kind lost. A creature
    /// that a spell holds owes it until a later look.
    fn share_losses(&mut self, runtime: &mut ChannelRuntimeV1, now_us: u64) {
        for &creature in &self.shared {
            let kind = |member: &&mut Member| member.creature == creature;
            let total = self
                .members
                .iter()
                .filter(|member| member.creature == creature)
                .fold(0_i64, |sum, member| sum.saturating_add(member.shed));
            for member in self.members.iter_mut().filter(kind) {
                let own = std::mem::take(&mut member.shed);
                member.debt = member.debt.saturating_add(total - own);
            }
        }
        let owing: Vec<_> = self
            .members
            .iter()
            .filter(|member| member.debt > 0)
            .map(|member| (member.actor, member.health, member.debt))
            .collect();
        for (actor, health, debt) in owing {
            if self
                .set_health(runtime, actor, health.saturating_sub(debt), now_us)
                .is_ok()
                && let Some(member) = self.members.iter_mut().find(|member| member.actor == actor)
            {
                member.debt = 0;
            }
        }
    }

    /// A monster cast an ability; the fight keeps it only for a rule that waits for it.
    pub fn hear_cast(
        &mut self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        (spell, occurrence): (&str, &str),
    ) {
        let Some(member) = self.members.iter().find(|member| member.actor == actor) else {
            return;
        };
        let waited = self.rules.iter().any(|rule| {
            matches!(&rule.when, BossWhen::Cast { creature, spell: wanted, .. }
                if creature == member.creature && wanted == spell)
        });
        if !waited
            || self.events.len() >= MAX_DUE
            || self.heard.iter().any(|heard| heard == occurrence)
        {
            return;
        }
        let at = runtime
            .read_actor_position(actor)
            .map_or(member.at, |place| place.position());
        self.events
            .push(Event::Cast(member.creature, spell.to_owned(), at));
        self.heard.push_back(occurrence.to_owned());
        if self.heard.len() > MAX_HEARD {
            self.heard.pop_front();
        }
    }

    fn leave_due(&mut self, runtime: &mut ChannelRuntimeV1, now_us: u64) {
        let leaving: Vec<_> = self
            .members
            .iter()
            .filter(|member| member.leaves_at.is_some_and(|due| now_us >= due))
            .map(|member| member.actor)
            .collect();
        for actor in leaving {
            self.remove(runtime, actor);
        }
    }

    fn open_portal(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
    ) -> Result<(), CarrierError> {
        let Some(portal) = self.room.current().and_then(|fight| fight.portal) else {
            return Ok(());
        };
        if !self.won {
            return Ok(());
        }
        let at = self
            .won_at
            .filter(|_| portal.at_death)
            .unwrap_or_else(|| super::opposed_forces::local(portal.at));
        if self.portal_open.is_none() {
            self.portal_open = Some(at);
            self.cues.push(Cue::Item {
                at,
                appearance: portal.item,
                remove: false,
            });
        }
        let leaving: Vec<_> = players
            .iter()
            .filter(|player| player.1.position() == at)
            .copied()
            .collect();
        if !leaving.is_empty() {
            (stage.eject)(runtime, leaving, super::opposed_forces::local(portal.to))?;
        }
        Ok(())
    }

    /// Turn what happened since the last tick into due rules.
    fn schedule(&mut self, stage: &Stage<'_>, now_us: u64) {
        for event in std::mem::take(&mut self.events) {
            for index in 0..self.rules.len() {
                let (rule, state) = (&self.rules[index], &mut self.states[index]);
                let mut starts = 1;
                let place = match (&rule.when, &event) {
                    (BossWhen::Start, Event::Start(at)) => *at,
                    (BossWhen::Faded { mark }, Event::Faded(gone)) if mark == gone => None,
                    (BossWhen::Cleared { .. } | BossWhen::Appears { .. }, Event::Presence(of))
                        if *of == index =>
                    {
                        None
                    }
                    (
                        BossWhen::Full { creature },
                        Event::Health {
                            creature: seen,
                            at,
                            healed: true,
                            ..
                        },
                    ) if creature == seen => Some(*at),
                    (
                        BossWhen::Step { creature, item },
                        Event::Health {
                            creature: seen,
                            at,
                            moved: true,
                            ..
                        },
                    ) if creature == seen && holds_item(stage, &self.placed, *at, *item) => {
                        Some(*at)
                    }
                    (BossWhen::Used { .. }, Event::Used(of, at, _)) if *of == index => Some(*at),
                    (BossWhen::UsedOn { .. } | BossWhen::UsedAt { .. }, Event::Used(of, at, _))
                        if self
                            .rules
                            .get(*of)
                            .is_some_and(|used| used.when == rule.when) =>
                    {
                        Some(*at)
                    }
                    (
                        BossWhen::BelowPoints { creature, health },
                        Event::Health {
                            creature: seen,
                            at,
                            health: left,
                            ..
                        },
                    ) if creature == seen && !state.fired => {
                        if *left > i64::from(*health) {
                            continue;
                        }
                        state.fired = true;
                        Some(*at)
                    }
                    (BossWhen::Death { creature, count }, Event::Death(dead, at))
                        if creature == dead =>
                    {
                        state.deaths = state.deaths.saturating_add(1);
                        if state.deaths < *count {
                            continue;
                        }
                        state.deaths = 0;
                        Some(*at)
                    }
                    (
                        BossWhen::Below { creature, percent },
                        Event::Health {
                            creature: seen,
                            at,
                            health,
                            maximum,
                            ..
                        },
                    ) if creature == seen && !state.fired => {
                        if !part(*health, *maximum, *percent) {
                            continue;
                        }
                        state.fired = true;
                        Some(*at)
                    }
                    (
                        BossWhen::Lost { creature, percent },
                        Event::Health {
                            creature: seen,
                            at,
                            maximum,
                            lost,
                            ..
                        },
                    ) if creature == seen && *lost > 0 => {
                        state.lost = state.lost.saturating_add(*lost);
                        let step = (maximum * i64::from(*percent) / 100).max(1);
                        if state.lost < step {
                            continue;
                        }
                        state.lost %= step;
                        Some(*at)
                    }
                    (
                        BossWhen::Hurt { creature },
                        Event::Health {
                            creature: seen,
                            at,
                            lost,
                            ..
                        },
                    ) if creature == seen && *lost > 0 => Some(*at),
                    (
                        BossWhen::Hit {
                            creature,
                            chance,
                            at_most,
                        },
                        Event::Health {
                            creature: seen,
                            at,
                            health,
                            struck,
                            ..
                        },
                    ) if creature == seen && (*at_most == 0 || *health <= i64::from(*at_most)) => {
                        starts = 0;
                        for _ in 0..(*struck).min(MAX_STRUCK) {
                            self.sequence = self.sequence.wrapping_add(1);
                            starts += u32::from(mix(self.sequence) % 100 < u64::from(*chance));
                        }
                        Some(*at)
                    }
                    (
                        BossWhen::Cast {
                            creature,
                            spell,
                            unless_all_hit,
                        },
                        Event::Cast(caster, cast, at),
                    ) if creature == caster && spell == cast => {
                        if !unless_all_hit.is_empty()
                            && state.all_hit(&self.members, unless_all_hit)
                        {
                            continue;
                        }
                        Some(*at)
                    }
                    _ => continue,
                };
                let endless = rule.every_ms.is_some() && rule.times == 0;
                let mut paid = matches!(event, Event::Used(_, _, true));
                if endless && starts > 0 {
                    // The trigger starts the clock of a rule without an end over again.
                    self.due.retain(|due| {
                        paid |= due.rule == index && due.paid;
                        due.rule != index
                    });
                }
                // A rule without an end has one clock, however many hits started it.
                for _ in 0..(if endless { starts.min(1) } else { starts }) {
                    if self.due.len() >= MAX_DUE && !paid {
                        break;
                    }
                    self.sequence = self.sequence.wrapping_add(1);
                    let jitter = mix(self.sequence) % (u64::from(rule.jitter_ms) + 1);
                    self.runs = self.runs.wrapping_add(1);
                    self.due.push(Due {
                        rule: index,
                        at_us: now_us + (u64::from(rule.delay_ms) + jitter) * 1_000,
                        left: (!endless).then(|| rule.times.saturating_sub(1)),
                        place,
                        done: 0,
                        tries: 0,
                        paid,
                        run: self.runs,
                    });
                }
            }
        }
    }

    fn run_due(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
        now_us: u64,
        feedback: &mut Feedback,
    ) {
        let (mut ready, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.due)
            .into_iter()
            .partition(|due| now_us >= due.at_us);
        self.due = waiting;
        ready.sort_by_key(|due| due.at_us);
        for mut due in ready {
            let Some(rule) = self.rules.get(due.rule).cloned() else {
                continue;
            };
            if !self.untouched(runtime, &rule) {
                // A spell holds one of its creatures; the whole run follows next tick.
                self.due.push(due);
                continue;
            }
            if self.waits_for_a_tile(due.run) {
                // The rest of the run is about creatures that are not there yet.
                self.due.push(due);
                continue;
            }
            // A run that already did a part of its actions ends them.
            if due.done > 0
                || due.tries > 0
                || rule
                    .only_if
                    .iter()
                    .all(|condition| self.holds(runtime, stage, (due.place, now_us), condition))
            {
                let mut failed = false;
                let mut waits = false;
                for (index, action) in rule.actions.iter().enumerate().skip(due.done) {
                    let mut turn = Turn {
                        runtime,
                        stage,
                        players,
                        now_us,
                        place: due.place,
                        run: due.run,
                        feedback,
                    };
                    if let Err(error) = self.act(&mut turn, action) {
                        if due.tries == 0 {
                            crate::gameplay_transport::operator_event(&format!(
                                "encounter_phase_deferred key={} reason={error:?}",
                                due.rule
                            ));
                        }
                        if is_repeatable(action) {
                            failed = true;
                            break;
                        }
                    }
                    due.done = index + 1;
                    due.tries = 0;
                    waits = due.done < rule.actions.len() && self.waits_for_a_tile(due.run);
                    if waits {
                        break;
                    }
                }
                if waits {
                    self.due.push(due);
                    continue;
                }
                if failed {
                    due.tries = due.tries.saturating_add(1);
                    due.at_us = now_us.saturating_add(AGAIN_US);
                    self.due.push(due);
                    continue;
                }
            }
            (due.done, due.tries, due.paid) = (0, 0, false);
            self.runs = self.runs.wrapping_add(1);
            due.run = self.runs;
            if let Some(every) = rule.every_ms
                && due.left != Some(0)
                && !self.won
            {
                due.left = due.left.map(|left| left - 1);
                due.at_us = due
                    .at_us
                    .max(now_us.saturating_sub(1_000_000))
                    .saturating_add(u64::from(every) * 1_000);
                self.due.push(due);
            }
        }
    }

    /// Bring what waits for a free tile, once a second.
    fn bring_late(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
        now_us: u64,
        feedback: &mut Feedback,
    ) {
        if self.late.is_empty() || now_us < self.late_at {
            return;
        }
        self.late_at = now_us.saturating_add(AGAIN_US);
        let mut turn = Turn {
            runtime,
            stage,
            players,
            now_us,
            place: None,
            run: 0,
            feedback,
        };
        for late in std::mem::take(&mut self.late) {
            turn.run = late.run();
            match late {
                Late::Birth { leaves_at, .. } if leaves_at.is_some_and(|end| now_us >= end) => {}
                Late::Birth {
                    creature,
                    health,
                    tile,
                    reach,
                    leaves_at,
                    effect,
                    ..
                } => {
                    let born = (creature, health);
                    if self
                        .bring(&mut turn, born, (tile, reach), leaves_at, effect)
                        .is_err()
                    {
                        self.late.push(late);
                    }
                }
                Late::Move(actor, to, _) => self.relocate(&mut turn, actor, to),
            }
        }
    }

    /// Put a creature of the fight on this tile or beside it, now or when a tile is free.
    fn relocate(
        &mut self,
        turn: &mut Turn<'_, '_>,
        actor: ExactActorRef,
        to: MovementLocalPosition,
    ) {
        let Some(index) = self.members.iter().position(|member| member.actor == actor) else {
            return;
        };
        self.late
            .retain(|late| !matches!(late, Late::Move(moved, ..) if *moved == actor));
        let free = around(to, 1)
            .into_iter()
            .find(|&tile| relocate(turn.runtime, turn.stage, actor, tile));
        match (free, self.members.get_mut(index)) {
            (Some(at), Some(member)) => member.at = at,
            _ => self.wait_for_a_tile(Late::Move(actor, to, turn.run)),
        }
    }

    fn waits_for_a_tile(&self, run: u64) -> bool {
        self.late.iter().any(|late| late.run() == run)
    }

    fn wait_for_a_tile(&mut self, late: Late) {
        if self.late.len() < MAX_DUE {
            self.late.push(late);
        }
    }

    /// Whether no player spell holds a creature that this rule changes.
    fn untouched(&self, runtime: &ChannelRuntimeV1, rule: &BossRule) -> bool {
        rule.actions.iter().all(|action| {
            let creature = match action {
                BossAction::Become { from: creature, .. }
                | BossAction::Remove { creature, .. }
                | BossAction::Heal { creature, .. }
                | BossAction::Lower { creature, .. }
                | BossAction::Match { creature, .. }
                | BossAction::Guard { creature, .. }
                | BossAction::Hold { creature, .. }
                | BossAction::Bring { creature, .. }
                | BossAction::Relocate { creature, .. } => creature,
                _ => return true,
            };
            self.actors(creature)
                .into_iter()
                .all(|actor| runtime.assert_actor_spell_unreserved(actor).is_ok())
        })
    }

    fn holds(
        &self,
        runtime: &ChannelRuntimeV1,
        stage: &Stage<'_>,
        (place, now_us): (Option<MovementLocalPosition>, u64),
        condition: &BossCondition,
    ) -> bool {
        let count = |creature: &String| {
            self.members
                .iter()
                .filter(|member| member.creature == creature)
                .count()
                + self.waiting(creature)
        };
        match condition {
            BossCondition::Alive { creature } => count(creature) > 0,
            BossCondition::Place { min, max } => {
                place.is_some_and(|place| between(place, *min, *max))
            }
            BossCondition::Marked { mark, on } => {
                self.marks.get(mark).is_some_and(|end| now_us < *end) == *on
            }
            BossCondition::On { creature, item } => self.members.iter().any(|member| {
                member.creature == creature && holds_item(stage, &self.placed, member.at, *item)
            }),
            BossCondition::Near {
                creature,
                other,
                tiles,
            } => self
                .members
                .iter()
                .filter(|member| member.creature == other)
                .any(|other| {
                    self.members.iter().any(|member| {
                        member.creature == creature
                            && member.at.floor == other.at.floor
                            && member.at.x.abs_diff(other.at.x) <= u32::from(*tiles)
                            && member.at.y.abs_diff(other.at.y) <= u32::from(*tiles)
                    })
                }),
            BossCondition::Beside { creature, tiles } => place.is_some_and(|place| {
                let tiles = u32::from(*tiles);
                self.members.iter().any(|member| {
                    member.creature == creature
                        && member.at.floor == place.floor
                        && member.at.x.abs_diff(place.x) <= tiles
                        && member.at.y.abs_diff(place.y) <= tiles
                })
            }),
            BossCondition::Health { creature, min, max } => self.members.iter().any(|member| {
                member.creature == creature
                    && (i64::from(*min)..=i64::from(*max)).contains(&member.health)
            }),
            BossCondition::Behind {
                creature,
                other,
                points,
            } => {
                let part = |creature: &String| {
                    let actor = *self.actors(creature).first()?;
                    let snapshot = runtime.companion_snapshot(actor).ok()?;
                    Some((
                        i128::from(snapshot.health),
                        i128::from(snapshot.maximum_health.max(1)),
                    ))
                };
                let (Some((low, low_of)), Some((high, high_of))) = (part(creature), part(other))
                else {
                    return false;
                };
                (high * low_of - low * high_of) * 100 > i128::from(*points) * low_of * high_of
            }
            BossCondition::Absent { creature } => count(creature) == 0,
            BossCondition::Counter { counter, min, max } => {
                (*min..=*max).contains(&self.counter(counter))
            }
            BossCondition::Group {
                creatures,
                min,
                max,
                within,
            } => {
                let living = self
                    .members
                    .iter()
                    .filter(|member| {
                        creatures.iter().any(|name| name == member.creature)
                            && within.is_none_or(|[min, max]| between(member.at, min, max))
                    })
                    .count()
                    + self
                        .late
                        .iter()
                        .filter(|late| {
                            matches!(late, Late::Birth { creature, tile, .. }
                                if creatures.iter().any(|name| name == creature)
                                    && within.is_none_or(|[min, max]| between(*tile, min, max)))
                        })
                        .count();
                (usize::from(*min)..=usize::from(*max)).contains(&living)
            }
            BossCondition::Visitor { min, max } => stage.players(runtime).is_ok_and(|players| {
                players
                    .iter()
                    .any(|player| between(player.1.position(), *min, *max))
            }),
            BossCondition::Within { creature, min, max } => self
                .members
                .iter()
                .any(|member| member.creature == creature && between(member.at, *min, *max)),
            BossCondition::Deaths { creature, min, max } => {
                (*min..=*max).contains(&self.deaths.get(creature.as_str()).copied().unwrap_or(0))
            }
        }
    }

    pub fn actors(&self, creature: &str) -> Vec<ExactActorRef> {
        self.members
            .iter()
            .filter(|member| member.creature == creature)
            .map(|member| member.actor)
            .collect()
    }

    /// The creatures of this name that wait for a free tile.
    fn waiting(&self, creature: &str) -> usize {
        self.late
            .iter()
            .filter(|late| late.creature() == Some(creature))
            .count()
    }

    fn act(&mut self, turn: &mut Turn<'_, '_>, action: &BossAction) -> Result<(), CarrierError> {
        match action {
            BossAction::Spawn { creature, .. } => self.spawn(turn, creature, action)?,
            BossAction::Become {
                from,
                to,
                health,
                here,
            } => {
                for actor in self.actors(from) {
                    if *here
                        && !self
                            .members
                            .iter()
                            .any(|member| member.actor == actor && Some(member.at) == turn.place)
                    {
                        continue;
                    }
                    self.become_form(turn.runtime, actor, to, *health, turn.now_us)?;
                }
                for late in &mut self.late {
                    if let Late::Birth {
                        creature,
                        health: start,
                        tile,
                        ..
                    } = late
                        && *creature == from.as_str()
                        && (!here || Some(*tile) == turn.place)
                    {
                        *creature = interned(to);
                        if !matches!(health, BossHealth::Keep) {
                            *start = *health;
                        }
                    }
                }
            }
            BossAction::SpawnForPlayers {
                by_vocation,
                at,
                counter,
            } => self.spawn_for_players(turn, (by_vocation, at), counter)?,
            BossAction::Remove {
                creature,
                within,
                here,
                pick,
            } => {
                let most = if *pick == 0 {
                    usize::MAX
                } else {
                    usize::from(*pick)
                };
                let leaving: Vec<_> = self
                    .members
                    .iter()
                    .filter(|member| {
                        member.creature == creature
                            && within.is_none_or(|[min, max]| between(member.at, min, max))
                            && (!here || Some(member.at) == turn.place)
                    })
                    .take(most)
                    .map(|member| member.actor)
                    .collect();
                let mut left = most.saturating_sub(leaving.len());
                for actor in leaving {
                    self.remove(turn.runtime, actor);
                }
                self.late.retain(|late| {
                    let goes = left > 0
                        && matches!(late, Late::Birth { creature: name, tile, .. }
                            if name == creature
                                && within.is_none_or(|[min, max]| between(*tile, min, max))
                                && (!here || Some(*tile) == turn.place));
                    left -= usize::from(goes);
                    !goes
                });
            }
            BossAction::Count { counter, by } => {
                let value = self.counter(counter).saturating_add_signed(*by);
                self.counters.insert(counter.clone(), value);
            }
            BossAction::Roll { counter, sides } => {
                self.sequence = self.sequence.wrapping_add(1);
                let rolled = mix(self.sequence) % u64::from((*sides).max(1));
                self.counters.insert(
                    counter.clone(),
                    u16::try_from(rolled).unwrap_or(0).saturating_add(1),
                );
            }
            BossAction::Limit { ms } => {
                self.deadline = turn.now_us.saturating_add(u64::from(*ms) * 1_000);
            }
            BossAction::Reflect { creature, percent } => {
                for actor in self.actors(creature) {
                    turn.runtime
                        .set_encounter_reflection(actor, u32::from(*percent))?;
                }
            }
            BossAction::Mend { .. } => self.mend(turn, action)?,
            BossAction::Heal { creature, amount } => {
                for actor in self.actors(creature) {
                    let healed = i64::from(self.roll(*amount));
                    let health = turn.runtime.companion_snapshot(actor)?.health;
                    self.heal(turn, actor, health + healed)?;
                }
            }
            BossAction::Lower { creature, amount } => {
                for actor in self.actors(creature) {
                    let lost = i64::from(self.roll(*amount));
                    let left = turn.runtime.companion_snapshot(actor)?.health - lost;
                    self.set_health(turn.runtime, actor, left, turn.now_us)?;
                }
            }
            BossAction::Match { creature, other } => {
                let Some(&other) = self.actors(other).first() else {
                    return Ok(());
                };
                let health = turn.runtime.companion_snapshot(other)?.health;
                for actor in self.actors(creature) {
                    self.heal(turn, actor, health)?;
                }
            }
            BossAction::Mark { mark, for_ms } => {
                if *for_ms == 0 {
                    self.marks.remove(mark);
                } else {
                    let end = turn.now_us.saturating_add(u64::from(*for_ms) * 1_000);
                    self.marks.insert(mark.clone(), end);
                }
            }
            BossAction::Guard { creature, percent } => {
                let rule = if *percent == 100 {
                    EncounterDamageRule::Immune
                } else {
                    EncounterDamageRule::Reduction { percent: *percent }
                };
                for actor in self.actors(creature) {
                    turn.runtime.set_encounter_damage_rule(actor, rule)?;
                }
            }
            BossAction::Hold { creature, still } => {
                for actor in self.actors(creature) {
                    turn.runtime.set_encounter_movement_locked(actor, *still)?;
                }
            }
            BossAction::Strike { .. } => self.strike(turn, action),
            BossAction::Say {
                creature,
                text,
                yell,
            } => {
                if let Some(speaker) = self.actors(creature).first() {
                    let talk = if *yell { YELL } else { SAY };
                    self.cues.push(Cue::Say(*speaker, talk, interned(text)));
                }
            }
            BossAction::Leave { creature, items } => {
                if let Some(at) = turn.place
                    && let Some(&actor) = self.actors(creature).first()
                    && let Some(item) = self.draw(items)
                {
                    self.lost_items.push(LostItem {
                        actor,
                        creature: interned(creature),
                        item: interned(item),
                        at,
                        hit: turn.run,
                    });
                }
            }
            BossAction::Cry { at, text, yell } => {
                // A line needs a speaker, although only its place is shown.
                let speaker = turn
                    .players
                    .first()
                    .map(|player| player.0)
                    .or_else(|| self.members.first().map(|member| member.actor));
                if let Some(speaker) = speaker {
                    let talk = if *yell { YELL } else { SAY };
                    for tile in self.places(turn, at, 1) {
                        self.cues
                            .push(Cue::Cry(speaker, tile, talk, interned(text)));
                    }
                }
            }
            BossAction::Dismiss { text } => {
                self.dismiss(turn.runtime, turn.stage, Some(text), turn.feedback)?;
            }
            BossAction::Drop { at, item, for_ms } => {
                let until_us = turn.now_us.saturating_add(u64::from(*for_ms) * 1_000);
                for at in self.places(turn, at, 1).into_iter().filter_map(tile_of) {
                    self.timed
                        .retain(|timed| timed.at != at || timed.item != *item);
                    self.put(at, *item);
                    self.timed.push(Timed {
                        until_us,
                        at,
                        item: *item,
                        before: None,
                        step_hit: None,
                    });
                }
            }
            BossAction::Turn {
                at,
                from,
                to,
                for_ms,
                step_hit,
            } => {
                for at in self.places(turn, at, 1).into_iter().filter_map(tile_of) {
                    if !self.stands(turn.stage, at, *from) {
                        continue;
                    }
                    let lasts = u64::from(self.roll(*for_ms)) * 1_000;
                    self.turn_object(at, *from, *to);
                    self.timed.push(Timed {
                        until_us: turn.now_us.saturating_add(lasts),
                        at,
                        item: *to,
                        before: Some(*from),
                        step_hit: step_hit
                            .as_ref()
                            .map(|hit| (PlayerHitKind::from_element(Some(&hit.kind)), hit.amount)),
                    });
                }
            }
            BossAction::Tell { text, within } => {
                turn.feedback.extend(
                    turn.players
                        .iter()
                        .filter(|player| {
                            within.is_none_or(|[min, max]| between(player.1.position(), min, max))
                        })
                        .filter_map(|player| Some((player.2?, interned(text)))),
                );
            }
            BossAction::Effect { at, effect } => {
                for tile in self.places(turn, at, 1) {
                    self.cues.push(Cue::Effect(tile, *effect));
                }
            }
            BossAction::Relocate { creature, to } => {
                let to = super::opposed_forces::local(*to);
                for actor in self.actors(creature) {
                    self.relocate(turn, actor, to);
                }
            }
            BossAction::Bring { creature, within } => {
                let Some(to) = turn.place else {
                    return Ok(());
                };
                let coming: Vec<_> = self
                    .members
                    .iter()
                    .filter(|member| {
                        member.creature == creature
                            && within.is_none_or(|[min, max]| between(member.at, min, max))
                    })
                    .map(|member| member.actor)
                    .collect();
                for actor in coming {
                    self.relocate(turn, actor, to);
                }
            }
            BossAction::Share { creature, on } => {
                let creature = interned(creature);
                if *on {
                    self.shared.insert(creature);
                } else {
                    self.shared.remove(creature);
                    for member in &mut self.members {
                        if member.creature == creature {
                            (member.shed, member.debt) = (0, 0);
                        }
                    }
                }
            }
            BossAction::Carry { moves } => carry(turn, &self.placed, moves)?,
            BossAction::Place { at, item } => {
                for &at in at {
                    self.put(at, *item);
                }
            }
            BossAction::Take { at, item } => {
                for &at in at {
                    self.take(at, *item);
                }
            }
            BossAction::Swap { at, from, to, pick } => {
                let mut tiles: Vec<_> = at
                    .iter()
                    .copied()
                    .filter(|&at| self.stands(turn.stage, at, *from))
                    .collect();
                if *pick > 0 {
                    self.shuffle(&mut tiles);
                    tiles.truncate(usize::from(*pick));
                }
                for at in tiles {
                    self.turn_object(at, *from, *to);
                }
            }
        }
        Ok(())
    }

    pub fn spawn(
        &mut self,
        turn: &mut Turn<'_, '_>,
        creature: &str,
        action: &BossAction,
    ) -> Result<(), CarrierError> {
        let BossAction::Spawn {
            or,
            at,
            count,
            at_most,
            health,
            lifetime_ms,
            effect,
            ..
        } = action
        else {
            return Ok(());
        };
        // One blocked tile holds one waiting creature, not one of every further run.
        let taken: Vec<_> = self
            .late
            .iter()
            .filter_map(|late| match late {
                Late::Birth { creature, tile, .. } => Some((*creature, *tile)),
                Late::Move(..) => None,
            })
            .collect();
        for tile in self.places(turn, at, *count) {
            let living: usize = std::iter::once(creature)
                .chain(or.iter().map(String::as_str))
                .map(|name| self.actors(name).len() + self.waiting(name))
                .sum();
            if *at_most > 0 && living >= usize::from(*at_most) {
                break;
            }
            // Index 0 is `creature` itself.
            let pick = if or.is_empty() {
                0
            } else {
                self.sequence = self.sequence.wrapping_add(1);
                usize::try_from(mix(self.sequence) % (or.len() as u64 + 1)).unwrap_or(0)
            };
            let name = pick
                .checked_sub(1)
                .and_then(|other| or.get(other))
                .map_or(creature, String::as_str);
            let life = lifetime_ms.map(|life| turn.now_us.saturating_add(u64::from(life) * 1_000));
            if taken.contains(&(interned(name), tile)) {
                continue;
            }
            self.bring(turn, (interned(name), *health), (tile, 1), life, *effect)?;
        }
        Ok(())
    }

    /// Bring one creature to a free tile at most `reach` tiles from `tile`.
    fn bring(
        &mut self,
        turn: &mut Turn<'_, '_>,
        (creature, health): (&'static str, BossHealth),
        (tile, reach): (MovementLocalPosition, i32),
        leaves_at: Option<u64>,
        effect: u16,
    ) -> Result<Arrival, CarrierError> {
        if self.members.len() >= usize::from(MAX_FIGHT_CREATURES) {
            return Ok(Arrival::Nowhere);
        }
        let maximum = turn.runtime.companion_policy(creature)?.maximum_health;
        let start = match health {
            BossHealth::Percent(percent) => maximum * i64::from(percent) / 100,
            BossHealth::Saved => self.saved.get(creature).copied().unwrap_or(maximum),
            BossHealth::Full | BossHealth::Keep => maximum,
        }
        .clamp(1, maximum);
        let free = around(tile, reach).into_iter().find(|&at| {
            (turn.stage.inside)(at)
                && (turn.stage.walkable)(turn.runtime, at)
                && turn.runtime.native_summon_cell_free(at)
        });
        let Some(at) = free else {
            self.wait_for_a_tile(Late::Birth {
                creature,
                health,
                tile,
                reach,
                leaves_at,
                effect,
                run: turn.run,
            });
            return Ok(Arrival::Late);
        };
        let Ok(spawned) = turn
            .runtime
            .commit_quest_creature_spawn(&[(creature, start, at)])
        else {
            // Only this creature is tried again; the others of its action are here already.
            self.wait_for_a_tile(Late::Birth {
                creature,
                health,
                tile,
                reach,
                leaves_at,
                effect,
                run: turn.run,
            });
            return Ok(Arrival::Late);
        };
        let Some(&actor) = spawned.first() else {
            return Ok(Arrival::Nowhere);
        };
        if effect > 0 {
            self.cues.push(Cue::Effect(at, effect));
        }
        self.members.push(Member {
            actor,
            creature,
            at,
            health: start,
            leaves_at,
            filled: false,
            hits: 0,
            shed: 0,
            debt: 0,
            joined: false,
        });
        Ok(Arrival::Here)
    }

    fn spawn_for_players(
        &mut self,
        turn: &mut Turn<'_, '_>,
        (by_vocation, at): (&BTreeMap<String, String>, &BossPlace),
        counter: &str,
    ) -> Result<(), CarrierError> {
        let mut came = 0_u16;
        for &(actor, _, session) in turn.players {
            let creature = session
                .and_then(|session| (turn.stage.vocation)(turn.runtime, actor, session))
                .and_then(|vocation| by_vocation.get(vocation));
            let (Some(creature), Some(&tile)) = (creature, self.places(turn, at, 1).first()) else {
                continue;
            };
            let creature = (interned(creature), BossHealth::Full);
            let arrival = self.bring(turn, creature, (tile, 3), None, 0)?;
            came += u16::from(arrival != Arrival::Nowhere);
        }
        self.counters.insert(counter.to_owned(), came);
        Ok(())
    }

    fn mend(&mut self, turn: &mut Turn<'_, '_>, action: &BossAction) -> Result<(), CarrierError> {
        let BossAction::Mend {
            healer,
            targets,
            tiles,
            amount,
            effect,
        } = action
        else {
            return Ok(());
        };
        let reach = u32::from(*tiles);
        for healer in self.actors(healer) {
            let Some(from) = self
                .members
                .iter()
                .find(|member| member.actor == healer)
                .map(|member| member.at)
            else {
                continue;
            };
            let hurt = self.members.iter().find_map(|member| {
                let near = member.actor != healer
                    && targets.iter().any(|target| target == member.creature)
                    && member.at.floor == from.floor
                    && member.at.x.abs_diff(from.x) <= reach
                    && member.at.y.abs_diff(from.y) <= reach;
                let snapshot = near
                    .then(|| turn.runtime.companion_snapshot(member.actor).ok())
                    .flatten()?;
                // A creature that a spell holds is healed by the next run.
                (snapshot.health > 0
                    && snapshot.health < snapshot.maximum_health
                    && turn
                        .runtime
                        .assert_actor_spell_unreserved(member.actor)
                        .is_ok())
                .then_some((member.actor, member.at, snapshot.health))
            });
            let Some((actor, at, health)) = hurt else {
                continue;
            };
            let healed = health + i64::from(self.roll(*amount));
            self.heal(turn, actor, healed)?;
            if *effect > 0 {
                self.cues.push(Cue::Effect(at, *effect));
            }
        }
        Ok(())
    }

    fn become_form(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        to: &str,
        health: BossHealth,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let to = interned(to);
        let maximum = runtime.companion_policy(to)?.maximum_health;
        let before = runtime.companion_snapshot(actor)?;
        let target = match health {
            BossHealth::Full => maximum,
            BossHealth::Keep => before.health,
            BossHealth::Saved => self.saved.get(to).copied().unwrap_or(maximum),
            BossHealth::Percent(percent) => maximum * i64::from(percent) / 100,
        }
        .clamp(1, maximum);
        // The health falls first: the new form may hold less than the old one has.
        if before.health > maximum {
            self.set_health(runtime, actor, maximum, now_us)?;
        }
        transform(runtime, actor, to)?;
        if let Some(member) = self.members.iter_mut().find(|member| member.actor == actor) {
            self.saved.insert(member.creature, before.health);
            member.creature = to;
        }
        self.set_health(runtime, actor, target, now_us)
    }

    /// Take a living creature out of the fight; it is no death.
    pub fn remove(&mut self, runtime: &mut ChannelRuntimeV1, actor: ExactActorRef) {
        let Some(index) = self.members.iter().position(|member| member.actor == actor) else {
            return;
        };
        let health = runtime
            .companion_snapshot(actor)
            .map_or(0, |snapshot| snapshot.health);
        // A creature that died or that a spell holds stays for the next tick.
        if health <= 0 || runtime.remove_encounter_actor(actor).is_err() {
            return;
        }
        let member = self.members.remove(index);
        self.saved.insert(member.creature, health);
    }

    /// Set the health and remember when that filled it up. A new form or a new creature that
    /// starts with full health was not healed.
    fn heal(
        &mut self,
        turn: &mut Turn<'_, '_>,
        actor: ExactActorRef,
        health: i64,
    ) -> Result<(), CarrierError> {
        let before = turn.runtime.companion_snapshot(actor)?;
        self.set_health(turn.runtime, actor, health, turn.now_us)?;
        if before.health < before.maximum_health
            && health >= before.maximum_health
            && let Some(member) = self.members.iter_mut().find(|member| member.actor == actor)
        {
            member.filled = true;
        }
        Ok(())
    }

    /// Set the health without a kill and without credit for anyone.
    fn set_health(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        actor: ExactActorRef,
        health: i64,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let before = runtime.companion_snapshot(actor)?;
        let target = health.clamp(1, before.maximum_health);
        if target > before.health {
            runtime.restore_encounter_creature_health(actor)?;
        }
        let damage = runtime.companion_snapshot(actor)?.health - target;
        if damage > 0 {
            let guard = runtime.encounter_damage_rule(actor);
            if guard.is_some() {
                runtime.set_encounter_damage_rule(
                    actor,
                    EncounterDamageRule::Reduction { percent: 0 },
                )?;
            }
            self.sequence = self.sequence.wrapping_add(1);
            let occurrence = format!(
                "boss-room-health:{}:{now_us}:{}",
                actor.actor_local_generation(),
                self.sequence
            );
            let mut binding = occurrence.as_bytes().to_vec();
            binding.push(0);
            binding.extend_from_slice(b"boss-room-health-v1");
            let lowered = runtime
                .borrow_exact_actor_commit_at_us(now_us)
                .commit_raw_creature_damage_batch(
                    &[actor],
                    OwnerDamageCommand {
                        target: before.state.policy.definition_key.as_bytes(),
                        occurrence: occurrence.as_bytes(),
                        binding: &binding,
                        damage,
                    },
                    |results| results.first().copied().ok_or(CarrierError::PlanConflict),
                );
            if let Some(guard) = guard {
                runtime.set_encounter_damage_rule(actor, guard)?;
            }
            lowered?;
        }
        if let Some(member) = self.members.iter_mut().find(|member| member.actor == actor) {
            member.health = target;
            // What the fight itself took is no hit.
            member.hits = runtime.creature_damage_clock(actor).unwrap_or(member.hits);
        }
        Ok(())
    }

    fn strike(&mut self, turn: &mut Turn<'_, '_>, action: &BossAction) {
        let BossAction::Strike {
            at,
            radius,
            count,
            kind,
            amount,
            effect,
        } = action
        else {
            return;
        };
        let kind = PlayerHitKind::from_element(Some(kind));
        let radius = i32::from(*radius);
        let centers = self.places(turn, at, *count);
        if *effect > 0 {
            for tile in centers.iter().flat_map(|&at| around(at, radius.min(4))) {
                if (turn.stage.inside)(tile) {
                    self.cues.push(Cue::Effect(tile, *effect));
                }
            }
        }
        for player in turn.players {
            let at = player.1.position();
            let Some(session) = player.2 else { continue };
            if !centers.iter().any(|center| {
                center.floor == at.floor
                    && center.x.abs_diff(at.x) <= radius.unsigned_abs()
                    && center.y.abs_diff(at.y) <= radius.unsigned_abs()
            }) {
                continue;
            }
            let amount = self.roll(*amount);
            self.hits.push(Hit {
                actor: player.0,
                session,
                amount,
                kind,
                occurrence: format!("boss-room:{}:{}", turn.now_us, self.sequence),
            });
        }
    }

    fn shuffle(&mut self, tiles: &mut [Position]) {
        for last in (1..tiles.len()).rev() {
            self.sequence = self.sequence.wrapping_add(1);
            let other = mix(self.sequence) % (last as u64 + 1);
            tiles.swap(last, usize::try_from(other).unwrap_or(0));
        }
    }

    fn draw<'a>(&mut self, items: &'a [BossItem]) -> Option<&'a str> {
        let total: u64 = items.iter().map(|entry| u64::from(entry.weight)).sum();
        self.sequence = self.sequence.wrapping_add(1);
        let mut left = mix(self.sequence).checked_rem(total)?;
        for entry in items {
            let weight = u64::from(entry.weight);
            if left < weight {
                return Some(&entry.item);
            }
            left -= weight;
        }
        None
    }

    fn roll(&mut self, [low, high]: [u32; 2]) -> u32 {
        self.sequence = self.sequence.wrapping_add(1);
        let span = u64::from(high.saturating_sub(low)) + 1;
        low.saturating_add(u32::try_from(mix(self.sequence) % span).unwrap_or(0))
    }

    /// The tiles of a place. An area gives up to `count` different free tiles.
    fn places(
        &mut self,
        turn: &Turn<'_, '_>,
        place: &BossPlace,
        count: u16,
    ) -> Vec<MovementLocalPosition> {
        let candidates = match place {
            BossPlace::Spots(spots) => {
                return spots
                    .iter()
                    .map(|at| super::opposed_forces::local(*at))
                    .collect();
            }
            BossPlace::Items { min, max, item } => {
                return square(*min, *max)
                    .filter(|&at| holds_item(turn.stage, &self.placed, at, *item))
                    .collect();
            }
            BossPlace::Whole { min, max } => return square(*min, *max).collect(),
            BossPlace::Creature(creature) => {
                return self
                    .members
                    .iter()
                    .filter(|member| member.creature == creature)
                    .map(|member| member.at)
                    .collect();
            }
            BossPlace::Here => match turn.place {
                Some(at) if count == 1 => return vec![at],
                Some(at) => around(at, 3),
                None => return Vec::new(),
            },
            BossPlace::Around { tiles } => match turn.place {
                Some(at) => around(at, i32::from(*tiles)),
                None => return Vec::new(),
            },
            BossPlace::Area { min, max } => square(*min, *max).collect(),
        };
        let mut candidates: Vec<_> = candidates
            .into_iter()
            .filter(|&at| {
                (turn.stage.inside)(at)
                    && (turn.stage.walkable)(turn.runtime, at)
                    && turn.runtime.native_summon_cell_free(at)
            })
            .collect();
        let mut chosen = Vec::new();
        while chosen.len() < usize::from(count) && !candidates.is_empty() {
            self.sequence = self.sequence.wrapping_add(1);
            let pick = mix(self.sequence) % candidates.len() as u64;
            chosen.push(candidates.swap_remove(usize::try_from(pick).unwrap_or(0)));
        }
        chosen
    }
}

/// What one run of a rule works on.
pub struct Turn<'a, 'b> {
    pub runtime: &'a mut ChannelRuntimeV1,
    pub stage: &'a Stage<'b>,
    pub players: &'a [Player],
    pub now_us: u64,
    pub place: Option<MovementLocalPosition>,
    pub run: u64,
    pub feedback: &'a mut Feedback,
}

/// The rule that waits for an offered item.
pub struct Wanted {
    rule: usize,
    pub at: MovementLocalPosition,
    refusals: Vec<BossRefusal>,
    keep: BossKeep,
    /// The item does not fit the vocation of the player, with the words for it.
    misfit: Option<Option<&'static str>>,
}

fn vocation_fits(tool: &BossTool, vocation: Option<&str>) -> bool {
    tool.vocation
        .as_deref()
        .is_none_or(|wanted| vocation == Some(wanted))
}

/// Add a creature of the wanted kinds that stands in the room and is not in the fight yet.
fn enlist(
    members: &mut Vec<Member>,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    inside: &dyn Fn(MovementLocalPosition) -> bool,
    (wanted, joined): (&[String], bool),
) {
    if members.len() >= usize::from(MAX_FIGHT_CREATURES)
        || members.iter().any(|member| member.actor == actor)
    {
        return;
    }
    let Ok(snapshot) = runtime.companion_snapshot(actor) else {
        return;
    };
    let key = &snapshot.state.policy.definition_key;
    if snapshot.health > 0 && wanted.contains(key) && inside(snapshot.position) {
        members.push(Member {
            actor,
            creature: interned(key),
            at: snapshot.position,
            health: snapshot.health,
            leaves_at: None,
            filled: false,
            hits: runtime.creature_damage_clock(actor).unwrap_or(0),
            shed: 0,
            debt: 0,
            joined,
        });
    }
}

/// The middle of an area and how far it reaches from there.
pub fn centre([min, max]: [Position; 2]) -> (MovementLocalPosition, u16) {
    let (wide, high) = (max.x.abs_diff(min.x), max.y.abs_diff(min.y));
    let middle = Position {
        x: min.x + wide / 2,
        y: min.y + high / 2,
        floor: min.floor,
    };
    (super::opposed_forces::local(middle), wide.max(high) / 2 + 1)
}

/// Every player's target follows from the tile before the shift.
fn carry(
    turn: &mut Turn<'_, '_>,
    placed: &BTreeSet<(Position, u16)>,
    moves: &[BossMove],
) -> Result<(), CarrierError> {
    let players = turn.stage.players(turn.runtime)?;
    let mut groups: Vec<_> = moves.iter().map(|step| (step, Vec::new())).collect();
    for player in players {
        if let Some((_, group)) = groups.iter_mut().find(|(step, _)| {
            let at = player.1.position();
            between(at, step.min, step.max)
                && step
                    .item
                    .is_none_or(|item| holds_item(turn.stage, placed, at, item))
        }) {
            group.push(player);
        }
    }
    for (step, group) in groups {
        if !group.is_empty() {
            let to = super::opposed_forces::local(step.to);
            (turn.stage.eject)(turn.runtime, group, to)?;
        }
    }
    Ok(())
}

pub fn swap(at: Position, from: u16, to: u16) -> Cue {
    Cue::Mirror {
        at,
        ids: [from; 4],
        appearance: to,
    }
}

fn part(health: i64, maximum: i64, percent: u8) -> bool {
    i128::from(health) * 100 <= i128::from(maximum) * i128::from(percent)
}

fn square(min: Position, max: Position) -> impl Iterator<Item = MovementLocalPosition> {
    let (min, max) = (
        super::opposed_forces::local(min),
        super::opposed_forces::local(max),
    );
    (min.x..=max.x).flat_map(move |x| {
        (min.y..=max.y).map(move |y| MovementLocalPosition {
            x,
            y,
            floor: min.floor,
        })
    })
}

/// Whether the tile holds this object now, from the map or placed by the fight.
fn holds_item(
    stage: &Stage<'_>,
    placed: &BTreeSet<(Position, u16)>,
    at: MovementLocalPosition,
    item: u16,
) -> bool {
    tile_of(at)
        .is_some_and(|at| placed.contains(&(at, item)) || (stage.mirror)(at, [item; 4]).is_some())
}

/// The map position of a tile, as rows write it.
fn tile_of(at: MovementLocalPosition) -> Option<Position> {
    Some(Position {
        x: u16::try_from(at.x).ok()?,
        y: u16::try_from(at.y).ok()?,
        floor: i8::try_from(at.floor.checked_neg()?).ok()?,
    })
}

pub fn between(at: MovementLocalPosition, min: Position, max: Position) -> bool {
    let (min, max) = (
        super::opposed_forces::local(min),
        super::opposed_forces::local(max),
    );
    at.floor == min.floor && (min.x..=max.x).contains(&at.x) && (min.y..=max.y).contains(&at.y)
}

impl Late {
    pub fn creature(&self) -> Option<&'static str> {
        match self {
            Self::Birth { creature, .. } => Some(creature),
            Self::Move(..) => None,
        }
    }

    pub fn run(&self) -> u64 {
        match self {
            Self::Birth { run, .. } | Self::Move(_, _, run) => *run,
        }
    }
}

/// Whether a part of this action that is already done does no harm when it runs again. A spawn
/// keeps the creatures that came, so it would bring them twice.
fn is_repeatable(action: &BossAction) -> bool {
    !matches!(
        action,
        BossAction::Heal { .. }
            | BossAction::Lower { .. }
            | BossAction::Mend { .. }
            | BossAction::Count { .. }
            | BossAction::SpawnForPlayers { .. }
    )
}

/// The square around a tile, the tile itself first.
fn around(at: MovementLocalPosition, radius: i32) -> Vec<MovementLocalPosition> {
    let mut tiles: Vec<_> = (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |y| (x, y)))
        .collect();
    tiles.sort_by_key(|(x, y)| x.abs().max(y.abs()));
    tiles
        .into_iter()
        .map(|(x, y)| MovementLocalPosition {
            x: at.x + x,
            y: at.y + y,
            floor: at.floor,
        })
        .collect()
}

impl DoorCall {
    /// The same step on the same door.
    fn is_same(&self, other: &Self) -> bool {
        (self.key, self.fight, self.door, self.at_us)
            == (other.key, other.fight, other.door, other.at_us)
    }

    /// A call whose fight is already over.
    #[cfg(any(test, feature = "test-support"))]
    pub fn after_the_fight(
        (actor, session): (ExactActorRef, GameSessionId),
        boss: &'static str,
        cooldown_s: u32,
    ) -> Self {
        Self {
            actor,
            session,
            boss,
            creature: "oteryn:creature.gnomevil",
            cooldown_s,
            waiting: "",
            at_us: 1,
            tried: false,
            key: 1,
            fight: 1,
            door: 0,
        }
    }
}

impl Registry {
    /// Tell the running boss fights what their creatures cast in this monster turn.
    pub fn hear_casts(
        &self,
        runtime: &ChannelRuntimeV1,
        proposals: &[crate::creature_auto_attack::ProfileAbilityProposal],
    ) {
        if proposals.is_empty() {
            return;
        }
        let Ok(mut active) = self.active.lock() else {
            return;
        };
        for phase in active.iter_mut() {
            let Fight::BossRoom(fight) = &mut phase.fight else {
                continue;
            };
            for cast in proposals {
                let spell = (cast.ability.key.as_str(), cast.occurrence.id().as_str());
                fight.hear_cast(runtime, cast.issuer, spell);
            }
        }
    }

    /// The creature of a running fight that this player points at, with the items that its
    /// rules wait for.
    pub fn wanted_items(
        &self,
        runtime: &ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        target: EntityRef,
    ) -> Option<(ExactActorRef, Vec<&'static str>)> {
        self.active
            .lock()
            .ok()?
            .iter()
            .find_map(|phase| match &phase.fight {
                Fight::BossRoom(fight) if fight.is_current(runtime) => {
                    fight.wanted_items(player, target)
                }
                _ => None,
            })
    }

    /// Offer an item to the fight of this creature; a claim must be settled.
    pub fn offer_item(
        states: &ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        offer: &ItemOffer<'_>,
    ) -> Option<ItemAnswer> {
        let mut active = states.encounter_phases.active.lock().ok()?;
        let phase = active.iter_mut().find(|phase| {
            matches!(&phase.fight, Fight::BossRoom(fight)
                if fight.is_current(runtime) && fight.answers(offer))
        })?;
        let Fight::BossRoom(fight) = &mut phase.fight else {
            return None;
        };
        let mut answer = None;
        super::stage::drive(states, &phase.room, &phase.cells, |stage| {
            answer = fight.offer_item(runtime, stage, offer);
            Ok(true)
        })
        .ok()?;
        answer
    }

    /// Finish the claim of this command, whichever fight holds it.
    pub fn settle_item(&self, command: CommandRef, taken: bool) {
        if let Ok(mut active) = self.active.lock() {
            for phase in active.iter_mut() {
                if let Fight::BossRoom(fight) = &mut phase.fight
                    && fight.settle_item(command, taken)
                {
                    return;
                }
            }
        }
    }

    /// Whether the player of this call still stands before the door of its running fight.
    pub fn waits_at_door(
        states: &ChannelSpellStates,
        runtime: &ChannelRuntimeV1,
        call: &DoorCall,
        now_us: u64,
    ) -> bool {
        let Ok(mut active) = states.encounter_phases.active.lock() else {
            return false;
        };
        let Some(phase) = active.iter_mut().find(|phase| {
            phase.key == call.key
                && matches!(&phase.fight, Fight::BossRoom(fight)
                    if fight.is_current(runtime) && fight.born == call.fight)
        }) else {
            return false;
        };
        let Fight::BossRoom(fight) = &mut phase.fight else {
            return false;
        };
        let mut waits = false;
        super::stage::drive(states, &phase.room, &phase.cells, |stage| {
            waits = fight.waits_at_door(runtime, stage, (call, now_us))?;
            Ok(true)
        })
        .is_ok()
            && waits
    }

    /// Keep new calls until the turns of their players. An old one that never tried to pay is
    /// dropped: its player left the server or steps again.
    pub fn queue_door_calls(&self, new: Vec<DoorCall>, now_us: u64) {
        let Ok(mut calls) = self.door_calls.lock() else {
            return;
        };
        calls.retain(|_, own| {
            own.retain(|open| {
                open.call.tried || now_us < open.call.at_us.saturating_add(DOOR_CALL_US)
            });
            !own.is_empty()
        });
        for call in new {
            calls.entry(call.session).or_default().push(OpenCall {
                call,
                payer: Weak::new(),
                refunding: false,
            });
        }
    }

    /// The oldest open call of this session with the right to settle it, or without the right
    /// while another settlement still runs. The call stays open until [`Self::close_door_call`].
    pub fn lease_door_call(&self, session: GameSessionId) -> Option<(DoorCall, Option<Arc<()>>)> {
        let mut calls = self.door_calls.lock().ok()?;
        let open = calls.get_mut(&session)?.first_mut()?;
        if open.payer.strong_count() > 0 {
            return Some((open.call.clone(), None));
        }
        let payer = Arc::new(());
        open.payer = Arc::downgrade(&payer);
        Some((open.call.clone(), Some(payer)))
    }

    /// Remember, before the payment starts, that it may be written. `false`: the call is
    /// gone, or its payment already goes back.
    pub fn try_door_call(&self, call: &DoorCall) -> bool {
        let Ok(mut calls) = self.door_calls.lock() else {
            return false;
        };
        let open = calls
            .get_mut(&call.session)
            .and_then(|own| own.iter_mut().find(|open| open.call.is_same(call)));
        match open {
            Some(open) if !open.refunding => {
                open.call.tried = true;
                true
            }
            _ => false,
        }
    }

    /// Remember, before the cooldown goes back, that this call may not pay again: the refund
    /// may be written although its answer is lost.
    pub fn refund_door_call(&self, call: &DoorCall) {
        if let Ok(mut calls) = self.door_calls.lock()
            && let Some(open) = calls
                .get_mut(&call.session)
                .and_then(|own| own.iter_mut().find(|open| open.call.is_same(call)))
        {
            open.refunding = true;
        }
    }

    /// The call is answered, or its payment was given back.
    pub fn close_door_call(&self, call: &DoorCall) {
        if let Ok(mut calls) = self.door_calls.lock()
            && let Some(own) = calls.get_mut(&call.session)
        {
            own.retain(|open| !open.call.is_same(call));
            if own.is_empty() {
                calls.remove(&call.session);
            }
        }
    }

    /// Finish a call at a door. The words are the welcome of a player who went in; `None`
    /// says that nobody did.
    pub fn answer_door(
        states: &ChannelSpellStates,
        runtime: &mut ChannelRuntimeV1,
        call: &DoorCall,
        admitted: bool,
    ) -> Option<Option<&'static str>> {
        let mut active = states.encounter_phases.active.lock().ok()?;
        let phase = active.iter_mut().find(|phase| {
            phase.key == call.key
                && matches!(&phase.fight, Fight::BossRoom(fight)
                    if fight.is_current(runtime) && fight.born == call.fight)
        })?;
        let Fight::BossRoom(fight) = &mut phase.fight else {
            return None;
        };
        let mut welcome = None;
        super::stage::drive(states, &phase.room, &phase.cells, |stage| {
            welcome = fight.answer_door(runtime, stage, call, admitted)?;
            Ok(true)
        })
        .ok()?;
        let member = (call.actor, call.session);
        if welcome.is_some() && !phase.participants.contains(&member) {
            phase.participants.push(member);
        }
        welcome
    }

    /// Take the items that hurt creatures lost and that are not saved yet.
    pub fn take_lost_items(&self) -> Vec<LostItem> {
        self.lost_items
            .lock()
            .map_or_else(|_| Vec::new(), |mut lost| std::mem::take(&mut *lost))
    }

    /// Remember a cooldown until it is written. By session, so a turn does not look at what
    /// the others owe.
    pub fn keep_kill_charge(&self, charge: KillCharge) {
        if let Ok(mut charges) = self.kill_charges.lock() {
            charges.entry(charge.session).or_default().push(charge);
        }
    }

    /// The cooldowns this session owes for bosses it helped to kill. They stay owed until
    /// [`Self::settle_kill_charge`], so a cancelled settlement loses none.
    pub fn kill_charges_of(&self, session: GameSessionId) -> Vec<KillCharge> {
        self.kill_charges
            .lock()
            .ok()
            .and_then(|charges| charges.get(&session).cloned())
            .unwrap_or_default()
    }

    /// The charge is written, or nobody can write it any more.
    pub fn settle_kill_charge(&self, charge: &KillCharge) {
        if let Ok(mut charges) = self.kill_charges.lock()
            && let Some(own) = charges.get_mut(&charge.session)
        {
            own.retain(|owed| owed != charge);
            if own.is_empty() {
                charges.remove(&charge.session);
            }
        }
    }

    /// The open cooldowns of the boss with this generation; the rewards of its death wait
    /// for them.
    pub fn kill_charges_of_death(&self, death: u64) -> Vec<KillCharge> {
        self.kill_charges.lock().map_or_else(
            |_| Vec::new(),
            |charges| {
                charges
                    .values()
                    .flatten()
                    .filter(|charge| charge.source == ChargeSource::Kill(death))
                    .cloned()
                    .collect()
            },
        )
    }

    /// Sessions with an open call at a door.
    pub fn door_callers(&self) -> Vec<GameSessionId> {
        self.door_calls
            .lock()
            .map(|calls| calls.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Taken items without an effect, unwritten cooldowns, and door entries that may be paid
    /// but are not answered.
    pub fn open_debts(&self) -> usize {
        let charges = self
            .kill_charges
            .lock()
            .map_or(0, |charges| charges.values().map(Vec::len).sum());
        let entries = self.door_calls.lock().map_or(0, |calls| {
            calls
                .values()
                .flatten()
                .filter(|open| open.call.tried)
                .count()
        });
        self.paid_uses.len() + charges + entries
    }

    /// Sessions that owe the cooldown of a kill, at most `limit`.
    pub fn kill_debtors(&self, limit: usize) -> Vec<GameSessionId> {
        self.kill_charges
            .lock()
            .map(|charges| charges.keys().take(limit).copied().collect())
            .unwrap_or_default()
    }
}
