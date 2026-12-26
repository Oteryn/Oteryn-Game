//! Source Megalomania native-think cadence; shared white-floor HP/Map owner.
//! Crystal201189f soul_war.lua1193–1212, three native form onThink callbacks.
use super::*;
use crate::durability::creature_source_items::MegalomaniaFloodCleanup;
use oteryn_gameplay_encounters::bosses::goshnars_megalomania::WhiteClock;
use oteryn_gameplay_entities::carrier::soul_war::SoulWarSpawnSource;
use std::sync::Arc;
pub(in crate::gameplay_transport) mod phases;
pub(in crate::gameplay_transport) mod sanity;
pub(in crate::gameplay_transport) mod splinter;
pub(super) const ASPECT: &str = "oteryn:creature.aspect_of_power";
pub(super) static FORMS: std::sync::LazyLock<[&str; 3]> =
    std::sync::LazyLock::new(|| MEGA_RULES.forms);
#[derive(Debug)]
pub(super) struct MegalomaniaCallbacks {
    boss: ExactActorRef,
    source: Arc<SoulWarSpawnSource>,
    white: WhiteClock,
    #[cfg(test)]
    white_intervals: u64,
    last: Option<ThinkOccurrence>,
    revert_ms: Option<u64>,
    flood: Option<Flood>,
    phases: phases::Phases,
    last_form: oteryn_gameplay_encounters::bosses::goshnars_megalomania::Form,
}
#[derive(Debug)]
struct Flood {
    occurrence: ThinkOccurrence,
    cleanup: MegalomaniaFloodCleanup,
    stage: FloodStage,
}

#[derive(Debug, PartialEq, Eq)]
enum FloodStage {
    AwaitingCommit,
    WakeRequested,
    Ready,
}

impl MegalomaniaCallbacks {
    pub(super) fn pending_flood(&self) -> Option<&MegalomaniaFloodCleanup> {
        self.flood
            .as_ref()
            .filter(|flood| flood.stage == FloodStage::AwaitingCommit)
            .map(|flood| &flood.cleanup)
    }

    pub(super) fn acknowledge_flood(&mut self) -> Result<(), ()> {
        let flood = self
            .flood
            .as_mut()
            .filter(|flood| flood.stage == FloodStage::AwaitingCommit)
            .ok_or(())?;
        flood.stage = FloodStage::WakeRequested;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn flood_progress_for_test(&self) -> FloodProgress {
        FloodProgress {
            intervals: self.white_intervals,
            last: self.last,
            pending: self.flood.as_ref().map(|flood| {
                (
                    flood.occurrence,
                    match flood.stage {
                        FloodStage::AwaitingCommit => "awaiting_commit",
                        FloodStage::WakeRequested => "wake_requested",
                        FloodStage::Ready => "ready",
                    },
                )
            }),
            revert_ms: self.revert_ms,
        }
    }

    pub(super) fn take_flood_wake(&mut self) -> bool {
        let Some(flood) = self
            .flood
            .as_mut()
            .filter(|flood| flood.stage == FloodStage::WakeRequested)
        else {
            return false;
        };
        flood.stage = FloodStage::Ready;
        true
    }

    pub(super) fn initialize(
        runtime: &mut ChannelRuntimeV1,
        native: &NativeGameplayState,
        room: &QualifiedNativeEntryRoom,
        boss: ExactActorRef,
    ) -> Result<Self, ()> {
        use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Role;
        if room.pinned_activity_source_room() != Some(Role::GoshnarsMegalomania)
            || !qualifies_source(runtime, native)
            || source_actor(runtime, native, boss).as_deref() != Some(FORMS[0])
            || runtime
                .read_actor_position(boss)
                .map_err(|_| ())?
                .position()
                != (MovementLocalPosition {
                    x: SOUL_ROOMS.megalomania_center.0,
                    y: SOUL_ROOMS.megalomania_center.1,
                    floor: SOUL_ROOMS.megalomania_center.2,
                })
            || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
            || runtime.map_revision_digest() != room.map_revision_digest()
            || super::super::soul_war_scene::source_map(room)
                .and_then(|map| map.facts.movement_item_facts(SOUL_ROOMS.white))
                .is_none()
        {
            return Err(());
        }
        // Crystal soul_war.lua:455-456 and boss_lever.lua:228-229:
        // the lever creates its literal Aspect with force=true at entry.
        runtime
            .spawn_soul_war_child(
                boss,
                ASPECT,
                MovementLocalPosition {
                    x: MEGA_RULES.aspect_spawn.0,
                    y: MEGA_RULES.aspect_spawn.1,
                    floor: MEGA_RULES.aspect_spawn.2,
                },
                |_, position| {
                    super::super::soul_war_scene::current_ground(room, position).map(|_| true)
                },
            )
            .map_err(|_| ())?;
        Ok(Self {
            boss,
            source: Arc::new(
                runtime
                    .qualify_soul_war_spawn_source(boss)
                    .map_err(|_| ())?,
            ),
            white: WhiteClock::default(),
            #[cfg(test)]
            white_intervals: 0,
            last: None,
            revert_ms: None,
            flood: None,
            phases: phases::Phases::at_birth(),
            last_form: oteryn_gameplay_encounters::bosses::goshnars_megalomania::Form::Purple,
        })
    }
    pub(super) fn next_due_ms(&self) -> Option<u64> {
        self.revert_ms
            .into_iter()
            .chain(self.phases.next_due_ms())
            .min()
    }
}
#[allow(clippy::too_many_arguments)]
pub(super) async fn drive(
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    occurrences: &[ThinkOccurrence],
    through: u64,
    execution_now: u64,
) -> Result<(), ()> {
    // The boss may die while the Flood's commit acknowledgement is pending.
    // Release just that unpublished callback so the original Think batch can
    // finish ahead of the copied death. The physical receipt remains durable.
    if let Some(owner) = states.soul_war_callbacks.megalomania.as_mut()
        && owner
            .flood
            .as_ref()
            .is_some_and(|flood| !runtime.contains_live_creature(flood.occurrence.actor))
    {
        owner.flood = None;
    }
    if states.soul_war_callbacks.sanity.pending.is_some() {
        return Ok(());
    }
    if splinter::next_due_us(runtime, native)?.is_some_and(|due| due <= through) {
        // The detached timer owner publishes this original XML occurrence
        // before the regular Think pass; no first-Think birth clock is invented.
        return Err(());
    }
    let owner = states.soul_war_callbacks.megalomania.as_ref().ok_or(())?;
    if !qualifies_source(runtime, native)
        || !runtime.soul_war_white_tile_source_current(&owner.source)
        || !map.validate_transaction(runtime).await
    {
        return Err(());
    }
    let needs_clock = occurrences.iter().any(|occurrence| {
        occurrence.actor == owner.boss
            && owner
                .last
                .is_none_or(|last| occurrence.sequence > last.sequence)
    }) && runtime
        .companion_snapshot(owner.boss)
        .is_ok_and(|boss| boss.health > 0);
    let utc = if needs_clock {
        Some(map.source_observed_seconds(runtime).await.ok_or(())?)
    } else {
        None
    };
    // Retained callbacks stay in ChannelSpellStates through every awaited read.
    // The publication below is one synchronous turn and always restores them.
    let mut owner = states.soul_war_callbacks.megalomania.take().ok_or(())?;
    let result = (|| {
        phases::cleanup(runtime, states, &mut owner)?;
        if owner
            .phases
            .next_due_ms()
            .is_some_and(|due| due <= through / 1000)
        {
            // The original timer needs its detached all-role name/Map read;
            // keep this actual Think batch reserved until that callback runs.
            return Err(());
        }
        if owner.revert_ms.is_some_and(|due| due <= through / 1000) {
            white::apply(runtime, states, room, native, &owner.source, execution_now)?;
            owner.revert_ms = None;
        }
        for &occurrence in occurrences {
            if occurrence.actor != owner.boss
                || owner
                    .last
                    .is_some_and(|last| occurrence.sequence <= last.sequence)
            {
                continue;
            }
            if !runtime.contains_live_creature(occurrence.actor) {
                continue;
            }
            let key = source_actor(runtime, native, owner.boss).ok_or(())?;
            if !FORMS.contains(&key.as_str()) {
                continue;
            }
            let utc = utc.ok_or(())?;
            let mut next = owner.white.clone();
            let pulse = next.think(1000).ok_or(())?;
            if pulse.warning {
                let scene = super::super::soul_war_scene::source_map(room).ok_or(())?;
                let at = runtime
                    .read_actor_position(owner.boss)
                    .map_err(|_| ())?
                    .position();
                let position = super::super::soul_war_scene::wire_position(at).ok_or(())?;
                let captured_name = native
                    .policies()
                    .policies()
                    .iter()
                    .find(|policy| policy.definition_key == key)
                    .and_then(|policy| {
                        oteryn_protocol_oteryn::entity_names::EntityDisplayName::new(
                            &policy.display_name,
                        )
                        .ok()
                    });
                let _ = scene
                    .facts
                    .emit_movement_speech(crate::map::facts::MovementSpeech {
                        speaker: owner.boss,
                        position,
                        talk_type: 36,
                        text: MEGA_RULES.wrath.into(),
                        captured_name,
                    });
            }
            let flood_due = if pulse.create {
                let Some(flood) = &owner.flood else {
                    let cells = white::grounded_arena_cells(room)?;
                    owner.flood = Some(Flood {
                        occurrence,
                        cleanup: MegalomaniaFloodCleanup::prepare(
                            runtime,
                            room,
                            native,
                            &owner.source,
                            occurrence,
                            &cells,
                        )
                        .map_err(|_| ())?,
                        stage: FloodStage::AwaitingCommit,
                    });
                    return Ok(());
                };
                if flood.occurrence != occurrence {
                    return Err(());
                }
                if flood.stage == FloodStage::AwaitingCommit {
                    return Ok(());
                }
                Some(
                    (execution_now / 1000)
                        .checked_add(MEGA_RULES.revert_ms)
                        .ok_or(())?,
                )
            } else {
                None
            };
            let mut defense_clock = states.soul_war_callbacks.sanity.clock.clone();
            if defense_clock.increase_when_due(utc).is_some() {
                let boss = runtime.companion_snapshot(owner.boss).map_err(|_| ())?;
                let expected = runtime.soul_war_megalomania_drain(&boss).map_err(|_| ())?;
                runtime
                    .increase_soul_war_megalomania(&boss, expected)
                    .map_err(|_| ())?;
            }
            states.soul_war_callbacks.sanity.clock = defense_clock;
            if let Some(due) = flood_due {
                white::create(
                    runtime,
                    states,
                    room,
                    native,
                    owner.boss,
                    occurrence.sequence,
                )?;
                owner.revert_ms = Some(due);
            }

            owner.white = next;
            owner.last = Some(occurrence);
            #[cfg(test)]
            {
                owner.white_intervals += 1;
            }
            if pulse.create {
                owner.flood = None;
            }
        }
        Ok(())
    })();
    states.soul_war_callbacks.megalomania = Some(owner);
    result
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MegaRules<'a> {
    lesser: &'a str,
    forms: [&'a str; 3],
    wrath: &'a str,
    vulnerable: &'a str,
    rage: &'a str,
    restored: &'a str,
    necromantic_focus: &'a str,
    revert_ms: u64,
    first_look: u32,
    last_look: u32,
    aspect_spawn: (i32, i32, i16),
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static MEGA_RULES: std::sync::LazyLock<MegaRules<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/soul-war-megalomania.json"
    ))
    .expect("invalid soul-war-megalomania content")
});

#[test]
fn loads_mega_rules() {
    assert!(MEGA_RULES.first_look <= MEGA_RULES.last_look);
}
