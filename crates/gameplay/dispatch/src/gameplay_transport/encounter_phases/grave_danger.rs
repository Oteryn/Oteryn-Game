//! Grave Danger boss mechanics on the source boss lever (Crystal grave_danger scripts).
use super::stage::{Cue, Player, SAY, Stage, YELL};
use super::*;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::map::boot::BundleMap;
use crate::map::overlay::TilePos;
use crate::player_lethal::PlayerHitKind;
use oteryn_gameplay_entities::carrier::OwnerDamageCommand;
use oteryn_gameplay_entities::carrier::encounter_damage::EncounterDamageRule;
use oteryn_gameplay_quests::quest::world_callbacks::{GraveDanger, GraveFight, Position};

const FIRE: &str = "You have been transformed into a Fire Elemental!";
const WATER: &str = "You have been transformed into a Water Elemental!";
const SPHERE_HEALS: &str = "The sphere's power heals the earl!";
const SPLINTER: &str = "The broken soul absorbs the power of the soul splinter!";
const SOUL_WHOLE: &str = "MY SOUL IS WHOLE AGAIN!";
const GALTHEN: &str = "Galthen... is that you?";
const SCREAM: &str = "AHHHHHHHHHHH!";
const CHESTPLATE: &str = "You hold the old chestplate of Galthein in front of you. It does not fit and far too old to withstand any attack.";

const POFF: u16 = 3;
const FIRE_AREA: u16 = 7;
const TELEPORT: u16 = 11;
const MAGIC_BLUE: u16 = 13;
const MAGIC_GREEN: u16 = 15;
const MORT_AREA: u16 = 18;
const GROUND_SHAKER: u16 = 35;
const ENERGY_AREA: u16 = 38;
const HOLY_DAMAGE: u16 = 40;
const ICE_AREA: u16 = 42;
const ICE_TORNADO: u16 = 43;
const HOLY_AREA: u16 = 50;
const THUNDER: u16 = 73;
/// Crystal's Cleansed Soul Splinter, left where a Tainted Soul Splinter died.
const CLEANSED_SPLINTER: u16 = 31160;

const FREE: EncounterDamageRule = EncounterDamageRule::Reduction { percent: 0 };

type Feedback = Vec<(GameSessionId, &'static str)>;

#[derive(Debug)]
struct Add {
    actor: ExactActorRef,
    at: MovementLocalPosition,
    step_us: u64,
}

#[derive(Debug)]
struct Hit {
    actor: ExactActorRef,
    session: GameSessionId,
    amount: u32,
    kind: PlayerHitKind,
    occurrence: String,
}

/// Scarlett Etzel's armor, mirrors and damage lock.
#[derive(Debug, Default)]
struct Scarlett {
    counted_hits: u64,
    armor_ready: u64,
    window_until: Option<u64>,
    shuffle_at: Option<u64>,
    /// Her health when the lock began; a lower value is a hit during the lock.
    locked_health: i64,
    locked_until: Option<u64>,
}

#[derive(Debug)]
pub(super) struct Grave {
    plan: GraveDanger,
    scope: (
        crate::foundation::RuntimeScopeRefV1,
        crate::foundation::ScopeOwnershipGeneration,
    ),
    boss: ExactActorRef,
    boss_creature: String,
    players: Vec<(ExactActorRef, GameSessionId)>,
    deadline: u64,
    won: bool,
    last_health: i64,
    lost: i64,
    sequence: u64,
    /// Earl Osam is channeling or Lord Azaram is the soul.
    away: bool,
    saved_health: i64,
    return_at: Option<u64>,
    adds: Vec<Add>,
    splinters: Vec<MovementLocalPosition>,
    absorbed: u8,
    needed: u8,
    next_cycle: Option<u64>,
    cycle: Option<u64>,
    pulses: u8,
    forms: Vec<(ExactActorRef, GameSessionId, bool)>,
    hits: Vec<Hit>,
    scarlett: Scarlett,
    pub(super) cues: Vec<Cue>,
}

impl Grave {
    pub(super) fn bind(
        runtime: &mut ChannelRuntimeV1,
        actors: &[ExactActorRef],
        players: &[(ExactActorRef, GameSessionId)],
        plan: &GraveDanger,
        now_us: u64,
    ) -> Result<Self, CarrierError> {
        let boss = *actors.first().ok_or(CarrierError::PlanConflict)?;
        match &plan.fight {
            GraveFight::DukeKrule { .. } | GraveFight::ScarlettEtzel { .. } => {}
            GraveFight::EarlOsam {
                channel_creature,
                sphere_creature,
                ..
            } => {
                runtime.companion_policy(channel_creature)?;
                runtime.companion_policy(sphere_creature)?;
            }
            GraveFight::LordAzaram {
                soul_creature,
                splinter_creature,
                ..
            } => {
                runtime.companion_policy(soul_creature)?;
                runtime.companion_policy(splinter_creature)?;
            }
        }
        let snapshot = runtime.companion_snapshot(boss)?;
        let health = snapshot.health;
        let boss_creature = snapshot.state.policy.definition_key.to_string();
        if let GraveFight::ScarlettEtzel {
            reduction_percent, ..
        } = plan.fight
        {
            runtime.track_encounter_hits_near(boss, snapshot.position, u8::MAX)?;
            runtime.set_encounter_damage_rule(
                boss,
                EncounterDamageRule::Reduction {
                    percent: reduction_percent,
                },
            )?;
        }
        Ok(Self {
            plan: plan.clone(),
            scope: runtime.encounter_owner_scope(),
            boss,
            boss_creature,
            players: players.to_vec(),
            deadline: now_us.saturating_add(u64::from(plan.limit_ms) * 1_000),
            won: false,
            last_health: health,
            lost: 0,
            sequence: 0,
            away: false,
            saved_health: health,
            return_at: None,
            adds: Vec::new(),
            splinters: Vec::new(),
            absorbed: 0,
            needed: 0,
            next_cycle: None,
            cycle: None,
            pulses: 0,
            forms: Vec::new(),
            hits: Vec::new(),
            scarlett: Scarlett::default(),
            cues: Vec::new(),
        })
    }

    pub(super) fn is_current(&self, runtime: &ChannelRuntimeV1) -> bool {
        runtime.encounter_owner_scope() == self.scope
    }

    pub(super) fn contains(&self, actor: ExactActorRef) -> bool {
        self.is_boss(actor)
    }

    pub(super) fn is_boss(&self, actor: ExactActorRef) -> bool {
        self.boss == actor
    }

    pub(super) fn projected_death(&mut self, actor: ExactActorRef, now_us: u64) -> bool {
        if self.is_boss(actor) && !self.won {
            self.won = true;
            self.deadline = now_us.saturating_add(u64::from(self.plan.after_kill_ms) * 1_000);
        }
        self.won
    }

    pub(super) fn victors(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<&[(ExactActorRef, GameSessionId)]>, CarrierError> {
        if !self.is_current(runtime) {
            return Err(CarrierError::ContentPinWorldMismatch);
        }
        Ok(self.won.then_some(&self.players))
    }

    fn form_look(&self, actor: ExactActorRef) -> Option<u32> {
        let GraveFight::DukeKrule {
            fire_look,
            water_look,
            ..
        } = self.plan.fight
        else {
            return None;
        };
        self.forms
            .iter()
            .find(|form| form.0 == actor)
            .map(|form| u32::from(if form.2 { fire_look } else { water_look }))
    }

    pub(super) fn advance(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        now_us: u64,
        feedback: &mut Feedback,
    ) -> Result<bool, CarrierError> {
        let players = stage.players(runtime)?;
        let live = runtime.contains_live_creature(self.boss);
        if now_us >= self.deadline || players.is_empty() || (!self.won && !live) {
            self.clear_forms(stage, &players);
            if !players.is_empty() {
                (stage.eject)(
                    runtime,
                    players,
                    super::opposed_forces::local(self.plan.exit),
                )?;
            }
            self.remove_adds(runtime)?;
            self.remove_splinters();
            if !self.won && runtime.contains_live_creature(self.boss) {
                runtime.remove_encounter_actor(self.boss)?;
            }
            return Ok(false);
        }
        if self.won {
            self.clear_forms(stage, &players);
            self.remove_adds(runtime)?;
            self.remove_splinters();
            return Ok(true);
        }
        if runtime.assert_actor_spell_unreserved(self.boss).is_err() {
            return Ok(true);
        }
        match self.plan.fight {
            GraveFight::DukeKrule { .. } => self.krule(runtime, &players, now_us, feedback),
            GraveFight::EarlOsam { .. } => self.osam(runtime, stage, &players, now_us)?,
            GraveFight::LordAzaram { .. } => self.azaram(runtime, now_us)?,
            GraveFight::ScarlettEtzel { .. } => self.scarlett(runtime, stage, &players, now_us)?,
        }
        Ok(true)
    }

    fn say(&mut self, talk: u8, text: &'static str) {
        self.cues.push(Cue::Say(self.boss, talk, text));
    }

    fn effect(&mut self, at: MovementLocalPosition, effect: u16) {
        self.cues.push(Cue::Effect(at, effect));
    }

    fn boss_at(&self, runtime: &ChannelRuntimeV1) -> Result<MovementLocalPosition, CarrierError> {
        Ok(runtime.companion_snapshot(self.boss)?.position)
    }

    fn clear_forms(&mut self, stage: &Stage<'_>, players: &[Player]) {
        for (actor, ..) in std::mem::take(&mut self.forms) {
            if let Some(player) = players.iter().find(|player| player.0 == actor)
                && !(stage.dead)(actor)
            {
                self.effect(player.1.position(), MAGIC_BLUE);
            }
        }
    }

    fn krule(
        &mut self,
        runtime: &ChannelRuntimeV1,
        players: &[Player],
        now_us: u64,
        feedback: &mut Feedback,
    ) {
        let GraveFight::DukeKrule {
            first_cycle_ms,
            cycle_ms,
            active_ms,
            pulse_ms,
            pulses,
            radius_squared,
            min_damage,
            max_damage,
            ..
        } = self.plan.fight
        else {
            return;
        };
        if let Some(due) = self.next_cycle {
            if now_us >= due {
                self.forms = players
                    .iter()
                    .filter_map(|player| {
                        let session = player.2?;
                        self.sequence += 1;
                        Some((player.0, session, mix(now_us ^ self.sequence) & 1 == 0))
                    })
                    .collect();
                feedback.extend(
                    self.forms
                        .iter()
                        .map(|form| (form.1, if form.2 { FIRE } else { WATER })),
                );
                self.cycle = Some(now_us);
                self.pulses = 0;
                self.next_cycle = Some(now_us + u64::from(cycle_ms) * 1_000);
            }
        } else if runtime
            .companion_snapshot(self.boss)
            .is_ok_and(|boss| boss.health < boss.maximum_health)
        {
            self.next_cycle = Some(now_us + u64::from(first_cycle_ms) * 1_000);
        }
        let Some(start) = self.cycle else {
            return;
        };
        if self.pulses < pulses
            && now_us >= start + u64::from(self.pulses) * u64::from(pulse_ms) * 1_000
        {
            self.pulses += 1;
            let standing: Vec<_> = self
                .forms
                .iter()
                .filter_map(|&(actor, session, fire)| {
                    let player = players.iter().find(|player| player.0 == actor)?;
                    Some((actor, session, fire, player.1.position()))
                })
                .collect();
            for &(_, _, fire, at) in &standing {
                for tile in blast(at, radius_squared) {
                    self.effect(tile, if fire { FIRE_AREA } else { ICE_AREA });
                }
            }
            let spots: Vec<_> = standing
                .iter()
                .map(|&(_, _, fire, at)| (at.x, at.y, fire))
                .collect();
            for (caster, victim) in opposed_pairs(&spots, radius_squared) {
                let (Some(source), Some(target)) = (standing.get(caster), standing.get(victim))
                else {
                    continue;
                };
                self.sequence += 1;
                let span = u64::from(max_damage.saturating_sub(min_damage)) + 1;
                let roll = mix(now_us ^ self.sequence) % span;
                self.hits.push(Hit {
                    actor: target.0,
                    session: target.1,
                    amount: min_damage.saturating_add(u32::try_from(roll).unwrap_or(0)),
                    kind: if source.2 {
                        PlayerHitKind::Fire
                    } else {
                        PlayerHitKind::Ice
                    },
                    occurrence: format!(
                        "grave-krule:{}:{}",
                        self.boss.actor_local_generation(),
                        self.sequence
                    ),
                });
            }
        }
        if now_us >= start + u64::from(active_ms) * 1_000 {
            for &(actor, ..) in &self.forms {
                if let Some(player) = players.iter().find(|player| player.0 == actor) {
                    self.cues.push(Cue::Effect(player.1.position(), MAGIC_BLUE));
                }
            }
            self.forms.clear();
            self.cycle = None;
        }
    }

    fn osam(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let GraveFight::EarlOsam {
            center,
            ref channel_creature,
            ref sphere_creature,
            ref spheres,
            threshold_percent,
            step_ms,
            sphere_heal,
            return_after_ms,
            scatter_radius,
        } = self.plan.fight
        else {
            return Ok(());
        };
        let (channel, sphere, spots) = (
            channel_creature.clone(),
            sphere_creature.clone(),
            spheres.clone(),
        );
        let center = super::opposed_forces::local(center);
        let boss = runtime.companion_snapshot(self.boss)?;
        if !self.away {
            // He channels only once he holds the centre; a refused move is tried again.
            if self.damage_reached(boss.health, boss.maximum_health, threshold_percent)
                && self.hold_centre(runtime, stage, center)?
            {
                transform(runtime, self.boss, &channel)?;
                self.away = true;
                self.lost = 0;
                self.return_at = None;
                runtime.set_encounter_damage_rule(self.boss, EncounterDamageRule::Immune)?;
                runtime.set_encounter_movement_locked(self.boss, true)?;
                self.spawn_adds(runtime, &sphere, &spots, now_us, step_ms)?;
                self.effect(center, ICE_TORNADO);
            }
            return Ok(());
        }
        self.hold_centre(runtime, stage, center)?;
        let mut index = 0;
        while index < self.adds.len() {
            let actor = self.adds[index].actor;
            if !runtime.contains_live_creature(actor) {
                let at = self.adds.remove(index).at;
                self.effect(at, ENERGY_AREA);
                continue;
            }
            if now_us >= self.adds[index].step_us {
                self.adds[index].step_us = now_us + u64::from(step_ms) * 1_000;
                let next = step_towards(self.adds[index].at, center);
                if next == center {
                    let healed =
                        boss_health(runtime, self.boss)?.saturating_add(i64::from(sphere_heal));
                    self.set_health(runtime, healed, now_us)?;
                    runtime.set_encounter_damage_rule(self.boss, EncounterDamageRule::Immune)?;
                    runtime.remove_encounter_actor(actor)?;
                    self.adds.remove(index);
                    self.effect(center, MAGIC_GREEN);
                    self.say(SAY, SPHERE_HEALS);
                    continue;
                }
                if relocate(runtime, stage, actor, next) {
                    self.adds[index].at = next;
                }
            }
            index += 1;
        }
        if !self.adds.is_empty() {
            return Ok(());
        }
        let due = *self
            .return_at
            .get_or_insert(now_us + u64::from(return_after_ms) * 1_000);
        if now_us < due {
            return Ok(());
        }
        let original = self.boss_creature.clone();
        transform(runtime, self.boss, &original)?;
        runtime.set_encounter_damage_rule(self.boss, FREE)?;
        runtime.set_encounter_movement_locked(self.boss, false)?;
        self.away = false;
        self.lost = 0;
        self.last_health = boss_health(runtime, self.boss)?;
        let at = self.boss_at(runtime)?;
        self.scatter(runtime, stage, players.to_vec(), at, scatter_radius, now_us)?;
        self.effect(at, ICE_AREA);
        Ok(())
    }

    /// Push whoever stands on the centre two tiles south and put the earl there.
    fn hold_centre(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        center: MovementLocalPosition,
    ) -> Result<bool, CarrierError> {
        if self.boss_at(runtime)? == center {
            return Ok(true);
        }
        let aside = MovementLocalPosition {
            x: center.x,
            y: center.y + 2,
            floor: center.floor,
        };
        let standing: Vec<_> = stage
            .players(runtime)?
            .into_iter()
            .filter(|player| player.1.position() == center)
            .collect();
        if !standing.is_empty() {
            (stage.eject)(runtime, standing, aside)?;
        }
        let creatures: Vec<_> = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .filter(|creature| creature.position == center)
            .map(|creature| creature.actor)
            .collect();
        for creature in creatures {
            if relocate(runtime, stage, creature, aside)
                && let Some(add) = self.adds.iter_mut().find(|add| add.actor == creature)
            {
                add.at = aside;
            }
        }
        Ok(relocate(runtime, stage, self.boss, center))
    }

    fn azaram(&mut self, runtime: &mut ChannelRuntimeV1, now_us: u64) -> Result<(), CarrierError> {
        let GraveFight::LordAzaram {
            ref soul_creature,
            ref splinter_creature,
            ref splinters,
            threshold_percent,
            soul_health_percent,
            absorbs,
            return_after_ms,
        } = self.plan.fight
        else {
            return Ok(());
        };
        let (soul_key, splinter_key, spots) = (
            soul_creature.clone(),
            splinter_creature.clone(),
            splinters.clone(),
        );
        let boss = runtime.companion_snapshot(self.boss)?;
        if !self.away {
            if self.damage_reached(boss.health, boss.maximum_health, threshold_percent) {
                let soul = runtime.companion_policy(&soul_key)?.maximum_health;
                // The health falls first: the soul profile holds less than the lord.
                self.saved_health = boss.health;
                let start = (soul * i64::from(soul_health_percent) / 100).max(1);
                self.set_health(runtime, start, now_us)?;
                transform(runtime, self.boss, &soul_key)?;
                runtime.set_encounter_damage_rule(self.boss, EncounterDamageRule::Immune)?;
                self.away = true;
                self.lost = 0;
                self.absorbed = 0;
                self.return_at = None;
                self.remove_splinters();
                self.spawn_adds(runtime, &splinter_key, &spots, now_us, 0)?;
                self.needed = absorbs.min(u8::try_from(self.adds.len()).unwrap_or(u8::MAX));
                self.effect(boss.position, HOLY_AREA);
            }
            return Ok(());
        }
        let mut index = 0;
        while index < self.adds.len() {
            let actor = self.adds[index].actor;
            if let Ok(snapshot) = runtime.companion_snapshot(actor)
                && snapshot.health > 0
            {
                self.adds[index].at = snapshot.position;
                index += 1;
            } else {
                // Its death leaves the cleansed splinter on the last tile.
                let at = self.adds.remove(index).at;
                self.splinters.push(at);
                self.cues.push(Cue::Item {
                    at,
                    appearance: CLEANSED_SPLINTER,
                    remove: false,
                });
            }
        }
        let soul = runtime.companion_snapshot(self.boss)?;
        let mut health = soul.health;
        if let Some(found) = self.splinters.iter().position(|at| *at == soul.position) {
            let at = self.splinters.remove(found);
            self.cues.push(Cue::Item {
                at,
                appearance: CLEANSED_SPLINTER,
                remove: true,
            });
            self.absorbed = self.absorbed.saturating_add(1);
            health = health
                .saturating_add(soul.maximum_health / i64::from(absorbs.max(1)))
                .min(soul.maximum_health);
            self.set_health(runtime, health, now_us)?;
            runtime.set_encounter_damage_rule(self.boss, EncounterDamageRule::Immune)?;
            self.effect(at, HOLY_DAMAGE);
            self.say(SAY, SPLINTER);
        }
        // A player's healing counts too: a full soul returns.
        if self.absorbed < self.needed && health < soul.maximum_health {
            return Ok(());
        }
        let due = *self
            .return_at
            .get_or_insert(now_us + u64::from(return_after_ms) * 1_000);
        if now_us < due {
            return Ok(());
        }
        let original = self.boss_creature.clone();
        transform(runtime, self.boss, &original)?;
        self.set_health(runtime, self.saved_health, now_us)?;
        self.remove_adds(runtime)?;
        self.remove_splinters();
        self.away = false;
        self.lost = 0;
        self.last_health = boss_health(runtime, self.boss)?;
        let at = self.boss_at(runtime)?;
        self.effect(at, MORT_AREA);
        self.say(YELL, SOUL_WHOLE);
        Ok(())
    }

    fn scarlett(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: &[Player],
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let GraveFight::ScarlettEtzel {
            squares_min,
            square_size,
            squares,
            mirrors,
            reduction_percent,
            lock_ms,
            burst_health_percent,
            blast_damage,
            ..
        } = self.plan.fight
        else {
            return Ok(());
        };
        let corners = mirror_corners(squares_min, square_size, squares);
        if self.scarlett.shuffle_at.is_some_and(|due| now_us >= due) {
            self.scarlett.shuffle_at = None;
            for at in mirror_grid(squares_min, square_size, squares) {
                if (stage.mirror)(at, mirrors).is_none() {
                    continue;
                }
                self.sequence += 1;
                let pick = usize::try_from(mix(now_us ^ self.sequence) % 4).unwrap_or(0);
                self.cues.push(Cue::Mirror {
                    at,
                    ids: mirrors,
                    appearance: mirrors[pick],
                });
                self.effect(super::opposed_forces::local(at), POFF);
            }
        }
        let boss = runtime.companion_snapshot(self.boss)?;
        if let Some(until) = self.scarlett.locked_until {
            if boss.health >= self.scarlett.locked_health && now_us < until {
                return Ok(());
            }
            if boss.health < self.scarlett.locked_health {
                self.say(SAY, SCREAM);
                self.effect(boss.position, POFF);
                let burst = boss.maximum_health * i64::from(burst_health_percent) / 100;
                for wave in 0..2 {
                    self.blast(players, boss.position, blast_damage, now_us, wave);
                }
                // A lethal burst leaves her open at one health, so a player's hit kills
                // her and carries the credit.
                if burst >= boss.health {
                    self.lower(runtime, boss.health - 1, now_us)?;
                    self.scarlett.counted_hits = runtime.encounter_health_and_hits(self.boss)?.2;
                    self.scarlett.locked_until = None;
                    runtime.set_encounter_movement_locked(self.boss, false)?;
                    return Ok(());
                }
                self.lower(runtime, burst, now_us)?;
            }
            // Neither the triggering attack nor the scripted burst heals her.
            self.scarlett.counted_hits = runtime.encounter_health_and_hits(self.boss)?.2;
            self.scarlett.locked_until = None;
            runtime.set_encounter_movement_locked(self.boss, false)?;
            runtime.set_encounter_damage_rule(
                self.boss,
                EncounterDamageRule::Reduction {
                    percent: reduction_percent,
                },
            )?;
            return Ok(());
        }
        // Count committed hits, including multiple attacks between phase ticks.
        let (_, maximum, hits) = runtime.encounter_health_and_hits(self.boss)?;
        let incoming = hits.saturating_sub(self.scarlett.counted_hits);
        if incoming > 0 {
            let maximum =
                u64::try_from(maximum).map_err(|_| CarrierError::InvalidCreatureHealth)?;
            // BL-scarlett. GraveFight has no wrong-hit healing field.
            let heal = incoming.saturating_mul(5_000).min(maximum);
            runtime.commit_source_creature_heal_batch(
                runtime.content_pin().server_artifact_digest(),
                &[(self.boss, self.boss_creature.clone(), maximum, heal)],
            )?;
            self.scarlett.counted_hits = hits;
        }
        if self
            .scarlett
            .window_until
            .is_none_or(|until| now_us > until)
        {
            return Ok(());
        }
        let solved = corners.iter().any(|square| {
            square.contains(boss.position)
                && square
                    .corners
                    .iter()
                    .zip(mirrors)
                    .all(|(&at, id)| (stage.mirror)(at, mirrors) == Some(id))
        });
        if solved {
            self.say(SAY, GALTHEN);
            self.scarlett.window_until = None;
            self.scarlett.locked_health = boss_health(runtime, self.boss)?;
            self.scarlett.locked_until = Some(now_us + u64::from(lock_ms) * 1_000);
            runtime.set_encounter_movement_locked(self.boss, true)?;
            runtime.set_encounter_damage_rule(self.boss, FREE)?;
        }
        Ok(())
    }

    /// The agony blast around her: a 5x5 square without its corners.
    fn blast(
        &mut self,
        players: &[Player],
        center: MovementLocalPosition,
        amount: u32,
        now_us: u64,
        wave: u8,
    ) {
        for dx in -2..=2_i32 {
            for dy in -2..=2_i32 {
                if dx.abs() + dy.abs() < 4 && wave == 0 {
                    self.effect(
                        MovementLocalPosition {
                            x: center.x + dx,
                            y: center.y + dy,
                            floor: center.floor,
                        },
                        GROUND_SHAKER,
                    );
                }
            }
        }
        for player in players {
            let at = player.1.position();
            let (dx, dy) = (at.x.abs_diff(center.x), at.y.abs_diff(center.y));
            let Some(session) = player.2 else { continue };
            if dx > 2 || dy > 2 || dx + dy == 4 {
                continue;
            }
            self.sequence += 1;
            self.hits.push(Hit {
                actor: player.0,
                session,
                amount,
                kind: PlayerHitKind::Undefined,
                occurrence: format!("grave-scarlett:{now_us}:{}", self.sequence),
            });
        }
    }

    /// Use of the chestplate or of a mirror by a living player of this fight.
    fn use_relic(
        &mut self,
        player: (ExactActorRef, GameSessionId),
        at: Position,
        appearance: u16,
        now_us: u64,
        feedback: &mut Feedback,
    ) -> bool {
        let GraveFight::ScarlettEtzel {
            armor,
            armor_item,
            armor_cooldown_ms,
            window_ms,
            shuffle_after_ms,
            squares_min,
            square_size,
            squares,
            mirrors,
            ..
        } = self.plan.fight
        else {
            return false;
        };
        if self.won || !self.players.contains(&player) {
            return false;
        }
        if at == armor && appearance == armor_item {
            // The donor removes the chestplate for a while; here it answers nothing.
            if now_us >= self.scarlett.armor_ready {
                self.scarlett.armor_ready = now_us + u64::from(armor_cooldown_ms) * 1_000;
                self.scarlett.window_until = Some(now_us + u64::from(window_ms) * 1_000);
                self.scarlett.shuffle_at = Some(now_us + u64::from(shuffle_after_ms) * 1_000);
                self.effect(super::opposed_forces::local(at), THUNDER);
                feedback.push((player.1, CHESTPLATE));
            }
            return true;
        }
        let Some(turn) = mirrors.iter().position(|id| *id == appearance) else {
            return false;
        };
        if !mirror_grid(squares_min, square_size, squares).contains(&at) {
            return false;
        }
        self.cues.push(Cue::Mirror {
            at,
            ids: mirrors,
            appearance: mirrors[(turn + 1) % 4],
        });
        self.effect(super::opposed_forces::local(at), POFF);
        true
    }

    fn damage_reached(&mut self, health: i64, maximum: i64, percent: u8) -> bool {
        let reached = count_damage(
            &mut self.lost,
            &mut self.last_health,
            health,
            maximum,
            percent,
        );
        reached && health > 0
    }

    /// Set the boss health without crediting anyone; it never kills.
    fn set_health(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        health: i64,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        runtime.set_encounter_damage_rule(self.boss, FREE)?;
        runtime.restore_encounter_creature_health(self.boss)?;
        let maximum = runtime.companion_snapshot(self.boss)?.maximum_health;
        self.lower(runtime, maximum - health.clamp(1, maximum), now_us)
    }

    fn lower(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        damage: i64,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        if damage <= 0 {
            return Ok(());
        }
        runtime.set_encounter_damage_rule(self.boss, FREE)?;
        let target = runtime.companion_snapshot(self.boss)?;
        self.sequence += 1;
        let occurrence = format!(
            "grave-health:{}:{now_us}:{}",
            self.boss.actor_local_generation(),
            self.sequence
        );
        let mut binding = occurrence.as_bytes().to_vec();
        binding.push(0);
        binding.extend_from_slice(b"grave-danger-health-v1");
        runtime
            .borrow_exact_actor_commit_at_us(now_us)
            .commit_raw_creature_damage_batch(
                &[self.boss],
                OwnerDamageCommand {
                    target: target.state.policy.definition_key.as_bytes(),
                    occurrence: occurrence.as_bytes(),
                    binding: &binding,
                    damage,
                },
                |results| results.first().copied().ok_or(CarrierError::PlanConflict),
            )?;
        Ok(())
    }

    fn spawn_adds(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        creature: &str,
        spots: &[Position],
        now_us: u64,
        step_ms: u32,
    ) -> Result<(), CarrierError> {
        self.remove_adds(runtime)?;
        let health = runtime.companion_policy(creature)?.maximum_health;
        for &spot in spots {
            let at = super::opposed_forces::local(spot);
            // A blocked spot spawns nothing; the phase never waits for a missing add.
            if let Ok(spawned) = runtime.commit_quest_creature_spawn(&[(creature, health, at)])
                && let Some(&actor) = spawned.first()
            {
                self.adds.push(Add {
                    actor,
                    at,
                    step_us: now_us + u64::from(step_ms) * 1_000,
                });
            }
        }
        Ok(())
    }

    fn remove_adds(&mut self, runtime: &mut ChannelRuntimeV1) -> Result<(), CarrierError> {
        while let Some(add) = self.adds.last() {
            if runtime.contains_live_creature(add.actor) {
                runtime.remove_encounter_actor(add.actor)?;
            }
            self.adds.pop();
        }
        Ok(())
    }

    fn remove_splinters(&mut self) {
        for at in std::mem::take(&mut self.splinters) {
            self.cues.push(Cue::Item {
                at,
                appearance: CLEANSED_SPLINTER,
                remove: true,
            });
        }
    }

    /// Players beside the earl land on a free tile at least three tiles away.
    fn scatter(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stage: &Stage<'_>,
        players: Vec<Player>,
        boss: MovementLocalPosition,
        radius: u8,
        now_us: u64,
    ) -> Result<(), CarrierError> {
        let offsets = scatter_offsets(i32::from(radius));
        for player in players {
            let at = player.1.position();
            if at.x.abs_diff(boss.x) + at.y.abs_diff(boss.y) != 1 {
                continue;
            }
            self.sequence += 1;
            let count = offsets.len().max(1);
            let first = usize::try_from(mix(now_us ^ self.sequence) % count as u64).unwrap_or(0);
            let free = (0..offsets.len())
                .filter_map(|turn| offsets.get((first + turn) % count))
                .map(|&(x, y)| MovementLocalPosition {
                    x: boss.x + x,
                    y: boss.y + y,
                    floor: boss.floor,
                })
                .find(|&tile| {
                    (stage.walkable)(runtime, tile) && runtime.native_summon_cell_free(tile)
                });
            if let Some(tile) = free {
                (stage.eject)(runtime, vec![player], tile)?;
                self.effect(tile, TELEPORT);
            }
        }
        Ok(())
    }
}

impl Registry {
    /// Duke Krule's elemental form of a player, shown in place of the chosen outfit.
    pub(in crate::gameplay_transport) fn grave_form_look(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
    ) -> Option<u32> {
        self.active.lock().ok()?.iter().find_map(|phase| {
            let Fight::GraveDanger(fight) = &phase.fight else {
                return None;
            };
            fight
                .is_current(runtime)
                .then(|| fight.form_look(actor))
                .flatten()
        })
    }

    /// Offer an item use to the live fight; `Some` carries the fight's answer.
    fn grave_use(
        &self,
        runtime: &ChannelRuntimeV1,
        player: (ExactActorRef, GameSessionId),
        at: Position,
        appearance: u16,
        now_us: u64,
    ) -> Option<(u64, Vec<Cue>, Feedback)> {
        let mut active = self.active.lock().ok()?;
        active.iter_mut().find_map(|phase| {
            let Fight::GraveDanger(fight) = &mut phase.fight else {
                return None;
            };
            if !fight.is_current(runtime) || !runtime.contains_live_creature(fight.boss) {
                return None;
            }
            let mut feedback = Vec::new();
            fight
                .use_relic(player, at, appearance, now_us, &mut feedback)
                .then(|| (phase.key, std::mem::take(&mut fight.cues), feedback))
        })
    }
}

/// Item use by a fight participant beside a relic of the active phase. `None` leaves the
/// use to the ordinary world callbacks.
pub(in crate::gameplay_transport) async fn use_relic(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    map: &BundleMap,
    pos: TilePos,
    placement_key: u64,
) -> Option<()> {
    let at = Position {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    let tile = super::opposed_forces::local(at);
    let appearance =
        crate::gameplay_transport::paced_movement::special_movement::tile_entries(map, tile)?
            .entries
            .into_iter()
            .find(|(key, _)| *key == placement_key)?
            .1
            .appearance_id;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let position = runtime.read_actor_position(actor).ok()?.position();
    if states.is_dead(actor)
        || position.floor != tile.floor
        || position.x.abs_diff(tile.x) > 1
        || position.y.abs_diff(tile.y) > 1
    {
        return None;
    }
    let (key, cues, feedback) = states.encounter_phases.grave_use(
        &runtime,
        (actor, session),
        at,
        appearance,
        owner.owner_now().get(),
    )?;
    super::stage::publish_map(map, &runtime, key, cues);
    for (session, message) in feedback {
        owner.states.chat.push_quest_feedback(session, message);
    }
    Some(())
}

/// Apply the player damage queued by the last tick, outside the registry lock.
pub(super) fn dispatch_hits(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    now: SemanticTimeMicros,
) {
    let Ok(mut registry) = states.encounter_phases.active.lock() else {
        return;
    };
    let hits: Vec<Hit> = registry
        .iter_mut()
        .filter_map(|phase| match &mut phase.fight {
            Fight::GraveDanger(fight) => Some(std::mem::take(&mut fight.hits)),
            _ => None,
        })
        .flatten()
        .collect();
    drop(registry);
    for hit in hits {
        if states.is_dead(hit.actor)
            || states.has_pending_spell_commit(hit.actor, hit.session)
            || runtime.assert_actor_spell_unreserved(hit.actor).is_err()
        {
            continue;
        }
        let _ = states.apply_typed_attack_damage_from(
            runtime,
            hit.actor,
            hit.session,
            hit.amount,
            hit.kind,
            &hit.occurrence,
            now,
            oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Creature(None),
        );
    }
}

fn transform(
    runtime: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
    creature: &str,
) -> Result<(), CarrierError> {
    let snapshot = runtime.companion_snapshot(actor)?;
    let change = runtime.prepare_creature_profile_transformation(&snapshot, creature)?;
    runtime.commit_creature_profile_transformation(change)?;
    Ok(())
}

fn boss_health(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Result<i64, CarrierError> {
    Ok(runtime.companion_snapshot(actor)?.health)
}

/// Move a creature when the tile is walkable and free.
fn relocate(
    runtime: &mut ChannelRuntimeV1,
    stage: &Stage<'_>,
    actor: ExactActorRef,
    to: MovementLocalPosition,
) -> bool {
    if !(stage.walkable)(runtime, to) || !runtime.native_summon_cell_free(to) {
        return false;
    }
    let mut movement = runtime.borrow_movement_position();
    let Ok(before) = movement.read(actor) else {
        return false;
    };
    movement
        .commit_creature_relocation(actor, before, to)
        .is_ok()
}

/// Add the health lost since the last look; healing never lowers the count.
fn count_damage(lost: &mut i64, last: &mut i64, health: i64, maximum: i64, percent: u8) -> bool {
    *lost = lost.saturating_add((*last - health).max(0));
    *last = health;
    i128::from(*lost) * 100 >= i128::from(maximum) * i128::from(percent)
}

/// One square of the arena with its mirror corners: top left, top right, bottom right,
/// bottom left.
struct Square {
    min: Position,
    size: u8,
    corners: [Position; 4],
}

impl Square {
    fn contains(&self, at: MovementLocalPosition) -> bool {
        let min = super::opposed_forces::local(self.min);
        let size = i32::from(self.size);
        at.floor == min.floor
            && (min.x..=min.x + size).contains(&at.x)
            && (min.y..=min.y + size).contains(&at.y)
    }
}

fn offset(at: Position, x: u16, y: u16) -> Position {
    Position {
        x: at.x.saturating_add(x),
        y: at.y.saturating_add(y),
        floor: at.floor,
    }
}

fn mirror_corners(min: Position, size: u8, squares: u8) -> Vec<Square> {
    let step = u16::from(size);
    (0..u16::from(squares))
        .flat_map(|x| (0..u16::from(squares)).map(move |y| (x, y)))
        .map(|(x, y)| {
            let min = offset(min, x * step, y * step);
            Square {
                min,
                size,
                corners: [
                    min,
                    offset(min, step, 0),
                    offset(min, step, step),
                    offset(min, 0, step),
                ],
            }
        })
        .collect()
}

/// Every mirror tile once.
fn mirror_grid(min: Position, size: u8, squares: u8) -> Vec<Position> {
    let step = u16::from(size);
    (0..=u16::from(squares))
        .flat_map(|x| (0..=u16::from(squares)).map(move |y| offset(min, x * step, y * step)))
        .collect()
}

/// The tiles of a rune-shaped blast.
fn blast(center: MovementLocalPosition, radius_squared: u16) -> Vec<MovementLocalPosition> {
    let limit = i32::from(radius_squared);
    let radius = i32::from(radius_squared.isqrt()).min(8);
    (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |y| (x, y)))
        .filter(|(x, y)| x * x + y * y <= limit)
        .map(|(x, y)| MovementLocalPosition {
            x: center.x + x,
            y: center.y + y,
            floor: center.floor,
        })
        .collect()
}

/// (caster, victim) indices of players of opposite forms inside the pulse.
fn opposed_pairs(players: &[(i32, i32, bool)], radius_squared: u16) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (caster, from) in players.iter().enumerate() {
        for (victim, to) in players.iter().enumerate() {
            let dx = u64::from(from.0.abs_diff(to.0));
            let dy = u64::from(from.1.abs_diff(to.1));
            if from.2 != to.2 && dx * dx + dy * dy <= u64::from(radius_squared) {
                pairs.push((caster, victim));
            }
        }
    }
    pairs
}

/// One tile along x first, then y, as Crystal's sphere walk.
fn step_towards(from: MovementLocalPosition, to: MovementLocalPosition) -> MovementLocalPosition {
    let mut next = from;
    if from.x != to.x {
        next.x += (to.x - from.x).signum();
    } else {
        next.y += (to.y - from.y).signum();
    }
    next
}

fn scatter_offsets(radius: i32) -> Vec<(i32, i32)> {
    (-radius..=radius)
        .flat_map(|x| (-radius..=radius).map(move |y| (x, y)))
        .filter(|(x, y)| x.abs().max(y.abs()) >= 3)
        .collect()
}

/// SplitMix64 finalizer for the fight's unpredictable choices.
fn mix(value: u64) -> u64 {
    let mut x = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

#[cfg(test)]
#[path = "grave_danger_tests.rs"]
mod tests;
