//! Ghulosh's Crystal phase callbacks, bound to the boss born in one activity Instance.
use super::*;
use crate::content::bosses::activity_template::library;
use crate::content::{CollisionClass, LogicalCell, ProjectV2AbilityArea};
use crate::foundation::{OwnerDamageCommand, RuntimeScopeRefV1};
use crate::map::boot::BundleCollisionIndexExt;
use crate::map::facts::MovementSpeech;
use oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal;
use oteryn_protocol_oteryn::entity_names::EntityDisplayName;
use oteryn_simulation_determinism::GameplayDecisionRoot;

const THRESHOLDS: [i64; 3] = [75, 50, 25];
// Crystal creaturescripts_ghulosh.lua:45-64. Four telegraphs, then one spawn.
const BOOK_RETURN_US: [u64; 5] = [4_000_000, 6_000_000, 8_000_000, 10_000_000, 12_000_000];
const TELEPORT_EFFECT: u16 = 11;
const DEATH_BEAM_EFFECT: u16 = 18;
const MONSTER_SAY: u8 = 36;

#[derive(Debug)]
enum Helper {
    Book(ExactActorRef),
    Concentrated(ExactActorRef),
    ConcentratedDue(MovementLocalPosition),
    Returning { death_us: u64, next: usize },
    BookDue,
}

#[derive(Debug)]
pub(super) struct GhuloshActivity {
    boss: ExactActorRef,
    stage: usize,
    reflections: u8,
    last_beam: Option<[u8; 32]>,
    helper: Helper,
}

impl NativeCallbacks {
    // Called at registry publication while the prepared room remains private.
    pub(in crate::gameplay_transport) fn register_ghulosh(
        &self,
        template: &str,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        active: &crate::content::ActiveGeneration,
    ) -> Result<(), ()> {
        if template != library::GHULOSH_TEMPLATE {
            return Ok(());
        }
        let native = active.native_gameplay().ok_or(())?;
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        owner.bind_current(runtime, room, native)?;
        owner.ghulosh = Some(GhuloshActivity {
            boss: exact_creature(runtime, library::GHULOSH)?,
            stage: 0,
            reflections: 0,
            last_beam: None,
            helper: Helper::Book(exact_creature(runtime, library::BOOK)?),
        });
        Ok(())
    }

    pub(in crate::gameplay_transport) fn ghulosh_death(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        begin: &SourceCreatureDeathSeal,
        death_us: u64,
    ) -> Result<bool, ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let Some(activity) = &mut owner.ghulosh else {
            return Ok(false);
        };
        if !begin.current_for(runtime) {
            return Err(());
        }
        activity.helper = match (&activity.helper, begin.definition_key()) {
            (Helper::Book(actor), library::BOOK) if *actor == begin.actor() => {
                Helper::ConcentratedDue(begin.position())
            }
            (Helper::Concentrated(actor), library::CONCENTRATED_DEATH)
                if *actor == begin.actor() =>
            {
                death_us
                    .checked_add(BOOK_RETURN_US[BOOK_RETURN_US.len() - 1])
                    .ok_or(())?;
                Helper::Returning { death_us, next: 0 }
            }
            _ => return Ok(false),
        };
        activity.try_spawn(runtime, room);
        Ok(true)
    }

    pub(in crate::gameplay_transport) fn qualify_ghulosh_beam(
        &self,
        issuer: ExactActorRef,
        spell: &mut crate::creature_damage_spell::SpellSource,
    ) -> Result<bool, ()> {
        if spell.ability.key != library::DEATH_BEAM {
            return Ok(false);
        }
        let owner = self.owner.try_lock().map_err(|_| ())?;
        let Some(activity) = &owner.ghulosh else {
            return Ok(false);
        };
        if issuer != activity.boss {
            return Err(());
        }
        qualify_deathgaze_source(spell)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the physical cast supplies its occurrence, exact issuer, admitted tiles and damage draw"
    )]
    pub(in crate::gameplay_transport) fn commit_ghulosh_beam(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        issuer: ExactActorRef,
        occurrence: &str,
        tiles: &[MovementLocalPosition],
        damage: u32,
        now: u64,
        settle: impl FnOnce(
            &mut ChannelRuntimeV1,
            ExactActorRef,
            crate::combat::CapturedRewardPrincipal,
        ),
    ) -> Result<(), ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let activity = owner
            .ghulosh
            .as_mut()
            .filter(|activity| activity.boss == issuer)
            .ok_or(())?;
        activity.commit_beam(runtime, room, occurrence, tiles, damage, now, settle)
    }
}

pub(in crate::gameplay_transport) fn qualify_deathgaze_source(
    spell: &mut crate::creature_damage_spell::SpellSource,
) -> Result<bool, ()> {
    if spell.creature_key != library::DEATHGAZE
        || spell.element.as_deref() != Some("death")
        || spell.minimum != 1200
        || spell.maximum != 1800
        || spell.needs_target
    {
        return Err(());
    }
    // Crystal ghulosh'_deathgaze.lua:66 carries the intended length as
    // the misspelled "lenght". Use the same native area calculator as other beams.
    spell.needs_direction = true;
    spell.area = Some(ProjectV2AbilityArea::Beam {
        length_tiles: 7,
        spread_tiles: 0,
    });
    Ok(true)
}
impl GhuloshActivity {
    pub(super) fn think(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        occurrences: &[crate::foundation::ThinkOccurrence],
    ) -> Result<(), ()> {
        let Ok(boss) = runtime.companion_snapshot(self.boss) else {
            return Ok(());
        };
        self.try_spawn(runtime, room);
        let Some(threshold) = THRESHOLDS.get(self.stage) else {
            return Ok(());
        };
        if occurrences
            .iter()
            .any(|occurrence| occurrence.actor == self.boss)
            && boss.state.policy.definition_key == library::GHULOSH
            && boss.health > 0
            && boss.health * 100 <= boss.maximum_health * threshold
        {
            let transformed = runtime
                .prepare_creature_profile_transformation(&boss, library::DEATHGAZE)
                .map_err(|_| ())?;
            let transformed = runtime
                .commit_creature_profile_transformation(transformed)
                .map_err(|_| ())?;
            self.stage += 1;
            self.reflections = 0;
            if let Some((map, position)) = map_cell(room, transformed.position)
                && let Ok(name) = EntityDisplayName::new(&transformed.state.policy.display_name)
            {
                map.facts.emit_movement_speech(MovementSpeech {
                    speaker: self.boss,
                    position,
                    talk_type: MONSTER_SAY,
                    text: "FEEL MY WRATH!!".into(),
                    captured_name: Some(name),
                });
            }
        }
        Ok(())
    }

    pub(super) fn next_due(&self) -> Option<u64> {
        let Helper::Returning { death_us, next } = self.helper else {
            return None;
        };
        death_us.checked_add(*BOOK_RETURN_US.get(next)?)
    }

    pub(super) fn advance_book_return(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
    ) {
        let Helper::Returning { death_us, next } = self.helper else {
            return;
        };
        if next + 1 == BOOK_RETURN_US.len() {
            self.helper = Helper::BookDue;
            self.try_spawn(runtime, room);
        } else if emit(
            runtime,
            room,
            position(library::BOOK_POSITION),
            TELEPORT_EFFECT,
        ) {
            self.helper = Helper::Returning {
                death_us,
                next: next + 1,
            };
        }
    }

    fn try_spawn(&mut self, runtime: &mut ChannelRuntimeV1, room: &QualifiedNativeEntryRoom) {
        self.helper = match self.helper {
            Helper::ConcentratedDue(at) => {
                let Ok(actor) = spawn(runtime, room, library::CONCENTRATED_DEATH, at) else {
                    return;
                };
                Helper::Concentrated(actor)
            }
            Helper::BookDue => {
                let Ok(actor) = spawn(
                    runtime,
                    room,
                    library::BOOK,
                    position(library::BOOK_POSITION),
                ) else {
                    return;
                };
                Helper::Book(actor)
            }
            _ => return,
        };
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "the beam carries its physical occurrence and settlement owner"
    )]
    fn commit_beam(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        occurrence: &str,
        tiles: &[MovementLocalPosition],
        damage: u32,
        now: u64,
        settle: impl FnOnce(
            &mut ChannelRuntimeV1,
            ExactActorRef,
            crate::combat::CapturedRewardPrincipal,
        ),
    ) -> Result<(), ()> {
        let Ok(boss) = runtime.companion_snapshot(self.boss) else {
            return Ok(());
        };
        let binding: [u8; 32] = Sha256::digest(occurrence.as_bytes()).into();
        if boss.state.policy.definition_key != library::DEATHGAZE || self.last_beam == Some(binding)
        {
            return Ok(());
        }
        if let Helper::Concentrated(actor) = self.helper
            && let Ok(helper) = runtime.companion_snapshot(actor)
            && helper.state.policy.definition_key == library::CONCENTRATED_DEATH
            && tiles.contains(&helper.position)
        {
            runtime
                .assert_actor_spell_unreserved(actor)
                .map_err(|_| ())?;
            runtime
                .assert_actor_spell_unreserved(self.boss)
                .map_err(|_| ())?;
            // TibiaWiki Secret Library Quest/Spoiler: the beam reflects 6000–8600.
            let mut seed = [0; 16];
            seed.copy_from_slice(&binding[..16]);
            let draw = deterministic_decision_u64(
                &GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest()),
                DecisionOccurrenceId::from_bytes(seed),
                "ghulosh_reflection",
                0,
            )
            .map_err(|_| ())?;
            let reflected =
                oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(draw, 6_000, 8_600);
            let mut commit_binding = occurrence.as_bytes().to_vec();
            commit_binding.push(0);
            commit_binding.extend_from_slice(&binding);
            let result = runtime
                .borrow_exact_actor_commit_at_us(now)
                .commit_damage(
                    actor,
                    OwnerDamageCommand {
                        target: library::CONCENTRATED_DEATH.as_bytes(),
                        occurrence: occurrence.as_bytes(),
                        binding: &commit_binding,
                        damage: i64::from(damage),
                    },
                )
                .map_err(|_| ())?;
            if result.applied
                && result.health_after == 0
                && let Some(winner) = runtime
                    .borrow_combat_death()
                    .top_damage_contributor(actor)
                    .map_err(|_| ())?
                    .present()
            {
                settle(
                    runtime,
                    actor,
                    crate::combat::CapturedRewardPrincipal {
                        character: winner.character,
                        lease_generation: winner.lease_generation,
                        session: winner.session,
                        actor: winner.actor,
                    },
                );
            }
            if boss.health > 1 {
                runtime
                    .borrow_exact_actor_commit_at_us(now)
                    .commit_damage(
                        self.boss,
                        OwnerDamageCommand {
                            target: library::DEATHGAZE.as_bytes(),
                            occurrence: occurrence.as_bytes(),
                            binding: &commit_binding,
                            damage: reflected.min(boss.health - 1),
                        },
                    )
                    .map_err(|_| ())?;
            }
            let reflections = self.reflections + 1;
            // TibiaWiki says several hits in the third stage. Amendment r2 selects three.
            if self.stage < THRESHOLDS.len() || reflections == 3 {
                let boss = runtime.companion_snapshot(self.boss).map_err(|_| ())?;
                let reverted = runtime
                    .prepare_creature_profile_transformation(&boss, library::GHULOSH)
                    .map_err(|_| ())?;
                runtime
                    .commit_creature_profile_transformation(reverted)
                    .map_err(|_| ())?;
            }
            self.reflections = reflections;
        }
        self.last_beam = Some(binding);
        for &at in tiles {
            emit(runtime, room, at, DEATH_BEAM_EFFECT);
        }
        Ok(())
    }
}

pub(in crate::gameplay_transport) fn spawn_initial(
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
) -> Result<(), ()> {
    if !matches!(
        runtime.binding().runtime_scope(),
        RuntimeScopeRefV1::Instance { .. }
    ) {
        return Err(());
    }
    for (key, at) in library::INITIAL_CREATURES {
        spawn(runtime, room, key, position(at))?;
    }
    Ok(())
}

fn exact_creature(runtime: &ChannelRuntimeV1, key: &str) -> Result<ExactActorRef, ()> {
    let actors = runtime.positioned_actor_census().map_err(|_| ())?;
    let mut matches = actors.into_iter().filter(|(actor, _, session)| {
        session.is_none() && runtime.matches_live_creature_identity(*actor, key.as_bytes())
    });
    let (actor, _, _) = matches.next().ok_or(())?;
    if matches.next().is_some() {
        return Err(());
    }
    Ok(actor)
}

fn position([x, y, z]: [i32; 3]) -> MovementLocalPosition {
    MovementLocalPosition {
        x,
        y,
        floor: z as i16,
    }
}

fn spawn(
    runtime: &mut ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    key: &str,
    at: MovementLocalPosition,
) -> Result<ExactActorRef, ()> {
    runtime
        .spawn_arena_opponent(key, at, |_, at| {
            let movement = room.movement_cells();
            let cell = LogicalCell {
                x: at.x,
                y: at.y,
                z: i32::from(at.floor),
            };
            Some(movement.index().lookup(movement.scope(), cell).ok()? == CollisionClass::Walkable)
        })
        .map_err(|_| ())
}

fn map_cell(
    room: &QualifiedNativeEntryRoom,
    at: MovementLocalPosition,
) -> Option<(&crate::map::boot::BundleMap, crate::map::overlay::TilePos)> {
    let crate::content::native_cell_lookup::NativeMovementCollisionIndex::Bundle(index) =
        room.movement_cells().index()
    else {
        return None;
    };
    Some((index.map(), visual_position(at)?))
}

fn emit(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    at: MovementLocalPosition,
    effect: u16,
) -> bool {
    let Some((map, tile)) = map_cell(room, at) else {
        return false;
    };
    // This map owns a fresh outbox for the activity. The usual native-cue
    // reader reads that outbox after proving the observing actor's scope.
    map.overlay.runtime_scope() == runtime.binding().runtime_scope()
        && map.facts.emit_movement_effect(tile, effect)
}

impl crate::gameplay_transport::channel_states::ChannelSessionStates {
    pub(in crate::gameplay_transport) fn register_ghulosh(
        &mut self,
        template: &str,
        runtime: &ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        active: &crate::content::ActiveGeneration,
    ) -> Result<(), crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError>
    {
        self.spell_states
            .get_mut()
            .native_callbacks
            .register_ghulosh(template, runtime, room, active)
            .map_err(|_| {
                crate::gameplay_transport::activity_runtime::ActivityRuntimeRegistrationError
            })
    }
}

#[cfg(test)]
impl NativeCallbacks {
    pub(in crate::gameplay_transport) fn ghulosh_return_for_test(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        now: u64,
    ) -> Result<(), ()> {
        let mut owner = self.owner.try_lock().map_err(|_| ())?;
        let activity = owner.ghulosh.as_mut().ok_or(())?;
        if activity.next_due().is_some_and(|due| due <= now) {
            activity.advance_book_return(runtime, room);
        }
        Ok(())
    }

    pub(in crate::gameplay_transport) fn ghulosh_think_for_test(
        &self,
        runtime: &mut ChannelRuntimeV1,
        room: &QualifiedNativeEntryRoom,
        actor: ExactActorRef,
        sequence: u64,
    ) -> Result<(), ()> {
        self.owner
            .try_lock()
            .map_err(|_| ())?
            .ghulosh
            .as_mut()
            .ok_or(())?
            .think(
                runtime,
                room,
                &[crate::foundation::ThinkOccurrence { actor, sequence }],
            )
    }
}
